"""Public XLSX XML, chart sheet, and worksheet handles."""

from __future__ import annotations

import json
import re
from datetime import date, datetime
from typing import TYPE_CHECKING, Any, Callable, Iterable, Literal, Mapping, Sequence

from ._pandas import sheet_to_frame, sheet_write_frame
from ._types import (
    XlsxAddress,
    XlsxAxisLayout,
    XlsxCellWrite,
    XlsxChart,
    XlsxChartCache,
    XlsxCoercion,
    XlsxColumn,
    XlsxCursor,
    XlsxDataError,
    XlsxFormulaGroup,
    XlsxImage,
    XlsxInputCell,
    XlsxInputRow,
    XlsxLayout,
    XlsxLink,
    XlsxLookupError,
    XlsxNote,
    XlsxObject,
    XlsxProjection,
    XlsxRecord,
    XlsxRecordOptions,
    XlsxRow,
    XlsxScalarOptions,
    XlsxSource,
    XlsxSparseRow,
    XlsxStoredCell,
    XlsxStyle,
    XlsxTableEdit,
    XlsxValue,
)
from ._xlsx_codec import (
    _decode_link,
    _decode_note,
    _decode_record,
    _decode_row,
    _decode_sparse_row,
    _decode_stored_cell,
    _decode_value,
    _dict_to_camel,
    _dict_to_snake,
    _encode_cell_write,
    _encode_input_cell,
    _encode_input_row,
    _encode_link,
    _encode_note,
    _encode_scalar,
    _encode_value,
)
from ._xlsx_objects import (
    _decode_chart,
    _decode_layout,
    _decode_object,
    _encode_chart,
    _encode_coercion,
    _encode_layout,
    _encode_object,
    _encode_table_column,
)

if TYPE_CHECKING:
    from ._xlsx_workbook import XlsxWorkbook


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
        tab = next(
            (t for t in meta["tabs"] if t["id"] == self._id and t["kind"] == "chartsheet"), None
        )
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
            raise XlsxDataError(
                "scalar_matrix does not accept display_format", code="ERR_XLSX_VALUE"
            )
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
                    if isinstance(rec, Mapping):
                        if k in rec:
                            row_vals.append(rec[k])
                        else:
                            row_vals.append({"skip": True})
                    elif isinstance(k, str) and hasattr(rec, k):
                        row_vals.append(getattr(rec, k))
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
                m = re.match(r"^\s*\$?([A-Za-z]+)\$?\d+\s*$", start)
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
