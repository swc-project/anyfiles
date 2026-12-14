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


# The last column of a worksheet (`XFD`).
_MAX_EXCEL_COLUMN = 16_384


def _excel_col_to_index(col: str) -> int:
    cleaned = col.strip().upper()
    if not cleaned or not cleaned.isalpha() or not cleaned.isascii():
        raise ValueError(f"invalid Excel column specification: {col!r}")
    # Check the length first so that a long selector never costs work in proportion to its size.
    if len(cleaned) > 3:
        raise ValueError(f"Excel column {col!r} is out of bounds (A..XFD)")
    idx = 0
    for ch in cleaned:
        idx = idx * 26 + (ord(ch) - ord("A") + 1)
    if idx > _MAX_EXCEL_COLUMN:
        raise ValueError(f"Excel column {col!r} is out of bounds (A..XFD)")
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


def _is_blank_header(val: Any) -> bool:
    return val is None or val == "" or (isinstance(val, float) and math.isnan(val))


def _resolve_header_row_indices(
    num_rows: int,
    header_levels: Sequence[int],
    skiprows: int | Sequence[int] | Callable[[int], bool] | None,
) -> list[int]:
    if skiprows is None or skiprows == 0:
        kept = list(range(num_rows))
    elif isinstance(skiprows, int):
        kept = list(range(skiprows, num_rows))
    elif callable(skiprows):
        kept = [i for i in range(num_rows) if not skiprows(i)]
    else:
        skip_set = set(skiprows)
        kept = [i for i in range(num_rows) if i not in skip_set]
    return [kept[h] for h in header_levels if 0 <= h < len(kept)]


def _fill_multiindex_headers(
    data: list[list[Any]],
    header_levels: Sequence[int],
    skiprows: int | Sequence[int] | Callable[[int], bool] | None,
    index_col: int | Sequence[int] | None,
) -> None:
    if len(header_levels) <= 1:
        return
    row_indices = _resolve_header_row_indices(len(data), header_levels, skiprows)
    if len(row_indices) <= 1:
        return

    index_cols: set[int] = set()
    if isinstance(index_col, int) and not isinstance(index_col, bool):
        index_cols.add(index_col)
    elif isinstance(index_col, Sequence) and not isinstance(index_col, (str, bytes)):
        for c in index_col:
            if isinstance(c, int) and not isinstance(c, bool):
                index_cols.add(c)

    width = len(data[row_indices[0]])
    for lvl_pos in range(len(row_indices) - 1):
        row = data[row_indices[lvl_pos]]
        last_parent: tuple[Any, ...] | None = None
        last_val: Any = None
        for col in range(width):
            if col in index_cols:
                last_parent = None
                last_val = None
                continue
            parent = tuple(data[row_indices[p]][col] for p in range(lvl_pos))
            if parent != last_parent:
                last_parent = parent
                last_val = None
            val = row[col]
            if not _is_blank_header(val):
                last_val = val
            elif last_val is not None:
                row[col] = last_val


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

    if not data:
        return pd.DataFrame(columns=list(names) if names is not None else None)

    max_width = max(len(r) for r in data)
    if max_width > 0:
        for row_vals in data:
            if len(row_vals) < max_width:
                row_vals.extend([None] * (max_width - len(row_vals)))

    if (
        isinstance(header, Sequence)
        and not isinstance(header, (str, bytes))
        and len(header) > 1
    ):
        _fill_multiindex_headers(data, header, skiprows, index_col)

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
    index_offset = len(idx_names) if index else 0
    merges_to_apply: list[tuple[int, int, int, int]] = []

    def _fmt_header_label(val: Any) -> Any:
        if val is None:
            return None
        if isinstance(val, (str, int, float, bool)):
            return val
        return str(val)

    n_col_levels = int(getattr(df.columns, "nlevels", 1)) if header is True else 1
    if header is not False:
        if header is True and n_col_levels > 1:
            col_tuples: list[tuple[Any, ...]] = [
                c if isinstance(c, tuple) else (c,) for c in col_list
            ]
            do_col_merge = merge_cells is True or merge_cells == "columns"
            for lvl in range(n_col_levels):
                if index:
                    prefix: list[Any] = (
                        [n if n is not None else None for n in idx_names]
                        if lvl == n_col_levels - 1
                        else [None] * index_offset
                    )
                else:
                    prefix = []
                level_vals: list[Any] = [
                    _fmt_header_label(t[lvl] if lvl < len(t) else None) for t in col_tuples
                ]
                if do_col_merge and lvl < n_col_levels - 1 and col_tuples:
                    run_start = 0
                    while run_start < len(col_tuples):
                        run_key = col_tuples[run_start][: lvl + 1]
                        run_val = level_vals[run_start]
                        run_end = run_start
                        if run_val is not None and run_val != "":
                            while (
                                run_end + 1 < len(col_tuples)
                                and col_tuples[run_end + 1][: lvl + 1] == run_key
                            ):
                                run_end += 1
                        if run_end > run_start:
                            for j in range(run_start + 1, run_end + 1):
                                level_vals[j] = None
                            r = startrow + 1 + lvl
                            c1 = startcol + 1 + index_offset + run_start
                            c2 = startcol + 1 + index_offset + run_end
                            merges_to_apply.append((r, c1, r, c2))
                        run_start = run_end + 1
                out_rows.append(prefix + level_vals)
        else:
            hdr_cols = col_list if header is True else list(header)
            hdr_row = ([n if n is not None else "" for n in idx_names] if index else []) + [
                _fmt_header_label(c) for c in hdr_cols
            ]
            out_rows.append(hdr_row)

    header_row_count = len(out_rows)
    raw_index_tuples: list[tuple[Any, ...]] = []

    for row_idx, row_vals in enumerate(df.itertuples(index=False, name=None)):
        row_cells: list[Any] = []
        if index:
            iv = df.index[row_idx]
            if isinstance(iv, tuple) and len(idx_names) > 1:
                raw_index_tuples.append(iv)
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
                raw_index_tuples.append((iv,))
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

    if index and merge_cells is True and len(idx_names) > 1 and raw_index_tuples:
        n_data = len(raw_index_tuples)
        for lvl in range(len(idx_names) - 1):
            run_start = 0
            while run_start < n_data:
                run_key = raw_index_tuples[run_start][: lvl + 1]
                run_val = out_rows[header_row_count + run_start][lvl]
                run_end = run_start
                if run_val is not None and run_val != "":
                    while (
                        run_end + 1 < n_data
                        and raw_index_tuples[run_end + 1][: lvl + 1] == run_key
                    ):
                        run_end += 1
                if run_end > run_start:
                    for j in range(run_start + 1, run_end + 1):
                        out_rows[header_row_count + j][lvl] = None
                    r1 = startrow + 1 + header_row_count + run_start
                    r2 = startrow + 1 + header_row_count + run_end
                    c = startcol + 1 + lvl
                    merges_to_apply.append((r1, c, r2, c))
                run_start = run_end + 1

    if out_rows:
        sheet.write_rows((startrow + 1, startcol + 1), out_rows, coercion=coercion)

    if merges_to_apply:
        from ._xlsx import _col_to_letters

        for r1, c1, r2, c2 in merges_to_apply:
            sheet.merge(f"{_col_to_letters(c1)}{r1}:{_col_to_letters(c2)}{r2}")

    layout_patch: dict[str, Any] = {}
    if freeze_panes is not None:
        fr, fc = freeze_panes
        if fr < 0 or fc < 0:
            raise ValueError(f"freeze_panes coordinates must be non-negative: {freeze_panes!r}")
        layout_patch["freeze_rows"] = int(fr)
        layout_patch["freeze_columns"] = int(fc)
    if autofilter and out_rows:
        from ._xlsx import _col_to_letters

        r1 = startrow + 1
        c1 = startcol + 1
        r2 = startrow + len(out_rows)
        c2 = startcol + max(len(r) for r in out_rows)
        layout_patch["auto_filter"] = f"{_col_to_letters(c1)}{r1}:{_col_to_letters(c2)}{r2}"
    if layout_patch:
        sheet.set_layout(layout_patch)
