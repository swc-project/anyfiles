"""Optional lazy-imported pandas DataFrame and Styler adapter for XLSX worksheets."""

from __future__ import annotations

import math
import re
from datetime import date, datetime, time, timedelta
from decimal import Decimal
from fractions import Fraction
from typing import Any, Callable, Hashable, Iterable, Literal, Mapping, Sequence

from ._types import (
    XlsxCoercion,
    XlsxError,
    XlsxFormula,
    XlsxRichText,
    XlsxTemporal,
)

_EXCEL_ERRORS = frozenset(
    {
        "#NULL!",
        "#DIV/0!",
        "#VALUE!",
        "#REF!",
        "#NAME?",
        "#NUM!",
        "#N/A",
        "#GETTING_DATA",
        "#SPILL!",
        "#CALC!",
        "#FIELD!",
        "#CONNECT!",
        "#BLOCKED!",
        "#UNKNOWN!",
    }
)


def _import_pandas() -> Any:
    try:
        import pandas as pd
    except ImportError as exc:
        raise ImportError(
            "pandas is required for to_frame() and write_frame(); install pandas to use them"
        ) from exc
    return pd


def _excel_col_to_index(col: str) -> int:
    cleaned = col.strip().upper()
    if not cleaned or not cleaned.isalpha() or not cleaned.isascii():
        raise ValueError(f"invalid Excel column specification: {col!r}")
    idx = 0
    for ch in cleaned:
        idx = idx * 26 + (ord(ch) - ord("A") + 1)
    return idx - 1


def _parse_excel_usecols(spec: str) -> list[int]:
    cols: list[int] = []
    seen: set[int] = set()
    for part in spec.split(","):
        token = part.strip()
        if not token:
            raise ValueError(f"invalid Excel usecols specification: {spec!r}")
        if ":" in token:
            bounds = token.split(":")
            if len(bounds) != 2:
                raise ValueError(f"invalid Excel column range: {token!r}")
            start = _excel_col_to_index(bounds[0])
            end = _excel_col_to_index(bounds[1])
            if start > end:
                raise ValueError(f"invalid Excel column range {token!r}: start > end")
            for c in range(start, end + 1):
                if c not in seen:
                    seen.add(c)
                    cols.append(c)
        else:
            c = _excel_col_to_index(token)
            if c not in seen:
                seen.add(c)
                cols.append(c)
    return cols


def _flatten_cell_for_frame(val: Any, formulas: Literal["cached", "text"]) -> Any:
    if isinstance(val, XlsxFormula):
        if formulas == "text":
            return f"={val.formula}"
        val = val.cached
    if isinstance(val, XlsxRichText):
        return "".join(r.text for r in val.rich_text)
    if isinstance(val, XlsxError):
        return val.error
    if isinstance(val, XlsxTemporal):
        return val.serial
    return val


def _rows_to_frame(
    row_iter: Iterable[Any],
    *,
    header: int | Sequence[int] | None = 0,
    names: Sequence[Hashable] | None = None,
    index_col: int | str | Sequence[int] | None = None,
    usecols: str | Sequence[int] | Sequence[str] | Callable[[Hashable], bool] | None = None,
    skiprows: int | Sequence[int] | Callable[[int], bool] | None = None,
    nrows: int | None = None,
    skipfooter: int = 0,
    na_values: Any = None,
    keep_default_na: bool = True,
    na_filter: bool = True,
    true_values: Iterable[Hashable] | None = None,
    false_values: Iterable[Hashable] | None = None,
    dtype: Any = None,
    dtype_backend: Literal["numpy_nullable", "pyarrow"] | None = None,
    converters: Mapping[Any, Callable[[Any], Any]] | None = None,
    decimal: str = ".",
    thousands: str | None = None,
    parse_dates: bool | Sequence[Any] = False,
    date_format: str | Mapping[Hashable, str] | None = None,
    comment: str | None = None,
    formulas: Literal["cached", "text"] = "cached",
) -> Any:
    pd = _import_pandas()
    from pandas.io.parsers.readers import TextParser

    # Determine early-stop row budget when nrows is specified, skipfooter == 0,
    # skiprows is not callable, and comment filtering is disabled.
    max_needed: int | None = None
    if nrows is not None and skipfooter == 0 and not callable(skiprows) and comment is None:
        hdr_extra = 0
        if header is not None:
            hdr_extra = (max(header) + 1) if isinstance(header, Sequence) else (int(header) + 1)
        skip_extra = 0
        if isinstance(skiprows, int):
            skip_extra = skiprows
        elif isinstance(skiprows, Sequence):
            skip_extra = len(skiprows)
        max_needed = hdr_extra + skip_extra + nrows

    data: list[list[Any]] = []
    expected_row = 1
    for row in row_iter:
        row_idx = getattr(row, "index", None)
        if isinstance(row_idx, int) and row_idx > expected_row:
            gap = row_idx - expected_row
            if max_needed is not None:
                remaining = max_needed - len(data)
                if remaining <= 0:
                    break
                gap = min(gap, remaining)
            data.extend([] for _ in range(gap))
            expected_row += gap
            if max_needed is not None and len(data) >= max_needed:
                break
        flat = [_flatten_cell_for_frame(v, formulas) for v in row.values]
        data.append(flat)
        expected_row = (row_idx + 1) if isinstance(row_idx, int) else (expected_row + 1)
        if max_needed is not None and len(data) >= max_needed:
            break

    if data:
        max_width = max(len(r) for r in data)
        if max_width > 0:
            for row_vals in data:
                if len(row_vals) < max_width:
                    row_vals.extend([None] * (max_width - len(row_vals)))

    resolved_usecols = _parse_excel_usecols(usecols) if isinstance(usecols, str) else usecols

    parser_kwargs: dict[str, Any] = {
        "header": header,
        "names": names,
        "index_col": index_col,
        "usecols": resolved_usecols,
        "skiprows": skiprows,
        "nrows": nrows,
        "skipfooter": skipfooter,
        "na_values": na_values,
        "keep_default_na": keep_default_na,
        "na_filter": na_filter,
        "true_values": true_values,
        "false_values": false_values,
        "dtype": dtype,
        "converters": converters,
        "decimal": decimal,
        "thousands": thousands,
        "parse_dates": parse_dates,
        "comment": comment,
    }
    if dtype_backend is not None:
        parser_kwargs["dtype_backend"] = dtype_backend
    if date_format is not None:
        parser_kwargs["date_format"] = date_format

    parser = TextParser(data, **parser_kwargs)
    return parser.read(nrows=nrows)


def sheet_to_frame(sheet: Any, **kwargs: Any) -> Any:
    formulas = kwargs.get("formulas", "cached")
    proj: dict[str, Any] = {
        "dates": "native",
        "formulas": "formula" if formulas == "text" else "cached",
        "rich_text": "text",
    }
    with sheet.rows(projection=proj) as cur:
        return _rows_to_frame(cur, **kwargs)


def scanned_sheet_to_frame(scanned: Any, **kwargs: Any) -> Any:
    return _rows_to_frame(scanned.rows, **kwargs)


_FLOAT_FMT_RE = re.compile(
    r"^(?P<prefix>[^%]*)%(?P<flags>[,+#0 -]*)(?:\d+)?(?:\.(?P<prec>\d+))?(?P<spec>[fFeEgG])(?P<suffix>[^%]*)$"
)


def _quote_excel_literal(text: str) -> str:
    if not text:
        return ""
    escaped = text.replace('"', '""')
    return f'"{escaped}"'


def _format_float_for_frame(val: float, float_format: str) -> Any:
    m = _FLOAT_FMT_RE.match(float_format)
    if m is not None:
        prefix = m.group("prefix")
        flags = m.group("flags") or ""
        prec_str = m.group("prec")
        spec = m.group("spec")
        suffix = m.group("suffix")
        prec = int(prec_str) if prec_str is not None else 6

        if spec in ("f", "F"):
            num_val = float(f"%.{prec}f" % val)
            base = "#,##0" if "," in flags else "0"
            num_fmt = f"{base}.{'0' * prec}" if prec > 0 else base
        elif spec in ("e", "E"):
            num_val = float(f"%.{prec}e" % val)
            exp_fmt = f"0.{'0' * prec}E+00" if prec > 0 else "0E+00"
            num_fmt = exp_fmt
        else:
            num_val = float(f"%.{prec}g" % val)
            num_fmt = "General"

        if prefix or suffix or num_fmt != "General":
            full_fmt = f"{_quote_excel_literal(prefix)}{num_fmt}{_quote_excel_literal(suffix)}"
            return {"value": num_val, "style": {"number_format": full_fmt}}
        return num_val

    formatted = float_format % val
    try:
        parsed = float(formatted)
        if math.isfinite(parsed):
            return parsed
    except ValueError:
        pass
    return val


def _convert_frame_cell(
    val: Any,
    *,
    pd: Any,
    na_rep: str,
    inf_rep: str,
    float_format: str | None,
    date_format: str | None,
    datetime_format: str | None,
    error_strings: Literal["text", "error"],
) -> Any:
    # Handle pandas NA / NaN / NaT
    try:
        if val is None or pd.isna(val):
            return na_rep if na_rep != "" else None
    except (TypeError, ValueError):
        pass

    if isinstance(val, bool):
        return val
    if isinstance(val, Decimal):
        f = float(val)
        return _convert_frame_cell(
            f,
            pd=pd,
            na_rep=na_rep,
            inf_rep=inf_rep,
            float_format=float_format,
            date_format=date_format,
            datetime_format=datetime_format,
            error_strings=error_strings,
        )
    if isinstance(val, Fraction):
        return str(val)
    if isinstance(val, timedelta):
        days = val.total_seconds() / 86400.0
        return {"value": days, "style": {"number_format": "0"}}
    if isinstance(val, datetime):
        if datetime_format:
            return {"value": val, "style": {"number_format": datetime_format}}
        return val
    if isinstance(val, date):
        if date_format:
            return {"value": val, "style": {"number_format": date_format}}
        return val
    if isinstance(val, time):
        return str(val)
    if isinstance(val, float):
        if math.isinf(val):
            return f"-{inf_rep}" if val < 0 else inf_rep
        if float_format is not None:
            return _format_float_for_frame(val, float_format)
        return val
    if isinstance(val, str):
        if error_strings == "error" and val in _EXCEL_ERRORS:
            return XlsxError(val)
        return val
    if hasattr(val, "item") and callable(val.item):
        return _convert_frame_cell(
            val.item(),
            pd=pd,
            na_rep=na_rep,
            inf_rep=inf_rep,
            float_format=float_format,
            date_format=date_format,
            datetime_format=datetime_format,
            error_strings=error_strings,
        )
    return val


def sheet_write_frame(
    sheet: Any,
    frame: Any,
    *,
    columns: Sequence[Hashable] | None = None,
    header: bool | Sequence[Hashable] = True,
    index: bool = True,
    index_label: Hashable | Sequence[Hashable] | None = None,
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
    pd = _import_pandas()
    df = frame.data if hasattr(frame, "data") and hasattr(frame, "_compute") else frame

    if columns is not None:
        df = df[list(columns)]

    out_rows: list[list[Any]] = []
    idx_names: list[Any] = []
    if index:
        if index_label is None:
            idx_names = list(df.index.names) if hasattr(df.index, "names") else [df.index.name]
        elif isinstance(index_label, (list, tuple)):
            idx_names = list(index_label)
        else:
            idx_names = [index_label]

    col_list = list(df.columns)
    if header is not False:
        hdr_cols = col_list if header is True else list(header)
        hdr_row = ([n if n is not None else "" for n in idx_names] if index else []) + [
            str(c) if not isinstance(c, (str, int, float, bool)) else c for c in hdr_cols
        ]
        out_rows.append(hdr_row)

    for row_idx, row_vals in enumerate(df.itertuples(index=False, name=None)):
        row_cells: list[Any] = []
        if index:
            iv = df.index[row_idx]
            if isinstance(iv, tuple) and len(idx_names) > 1:
                for part in iv:
                    row_cells.append(
                        _convert_frame_cell(
                            part,
                            pd=pd,
                            na_rep=na_rep,
                            inf_rep=inf_rep,
                            float_format=float_format,
                            date_format=date_format,
                            datetime_format=datetime_format,
                            error_strings=error_strings,
                        )
                    )
            else:
                row_cells.append(
                    _convert_frame_cell(
                        iv,
                        pd=pd,
                        na_rep=na_rep,
                        inf_rep=inf_rep,
                        float_format=float_format,
                        date_format=date_format,
                        datetime_format=datetime_format,
                        error_strings=error_strings,
                    )
                )
        for val in row_vals:
            row_cells.append(
                _convert_frame_cell(
                    val,
                    pd=pd,
                    na_rep=na_rep,
                    inf_rep=inf_rep,
                    float_format=float_format,
                    date_format=date_format,
                    datetime_format=datetime_format,
                    error_strings=error_strings,
                )
            )
        out_rows.append(row_cells)

    if out_rows:
        sheet.write_rows((startrow + 1, startcol + 1), out_rows, coercion=coercion)

    layout_patch: dict[str, Any] = {}
    if freeze_panes is not None:
        fr, fc = freeze_panes
        if fr > 0:
            layout_patch["freeze_rows"] = fr
        if fc > 0:
            layout_patch["freeze_columns"] = fc
    if autofilter and out_rows:
        from ._xlsx import _col_to_letters

        r1 = startrow + 1
        c1 = startcol + 1
        r2 = startrow + len(out_rows)
        c2 = startcol + max(len(r) for r in out_rows)
        layout_patch["auto_filter"] = f"{_col_to_letters(c1)}{r1}:{_col_to_letters(c2)}{r2}"
    if layout_patch:
        sheet.set_layout(layout_patch)
    _ = merge_cells
