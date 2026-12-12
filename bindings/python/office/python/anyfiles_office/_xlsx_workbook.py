"""Public XLSX workbook handle and read/write/inspect entry points."""

from __future__ import annotations

import json
from datetime import datetime
from os import PathLike
from typing import Any, Literal, Mapping, Sequence

from . import _native
from ._types import (
    XlsxAddress,
    XlsxBookView,
    XlsxCalculation,
    XlsxChainEntry,
    XlsxChart,
    XlsxCoreProperties,
    XlsxCursor,
    XlsxDefinedName,
    XlsxExtendedProperties,
    XlsxInfo,
    XlsxLimits,
    XlsxLinkedProperty,
    XlsxPropertyNumber,
    XlsxSource,
    XlsxStyle,
    XlsxTab,
    XlsxWorkbookProtection,
    XlsxWriteOptions,
)
from ._xlsx_codec import (
    _bytes_chunks,
    _dict_to_camel,
    _dict_to_snake,
    _encode_limits,
    _workbook_source,
)
from ._xlsx_objects import (
    _decode_core_props,
    _decode_custom_prop,
    _decode_info,
    _encode_chart,
    _encode_core_props,
    _encode_custom_prop,
    _encode_write_options,
)
from ._xlsx_worksheet import XlsxChartSheet, XlsxSheet, XlsxXml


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
    def has_content_edits(self) -> bool:
        """Edits can invalidate cached results. False does not prove a cache is current."""
        return self._meta()["hasContentEdits"]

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
    opts: dict[str, Any] = {"spool": spool}
    if lim_dict is not None:
        opts["limits"] = lim_dict
    if opaque:
        opts["opaque"] = list(opaque)
    opts_json = json.dumps(opts)
    with _workbook_source(source, max_in, spool) as (kind, payload):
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
    spool: Literal["auto", "disk", "memory"] = "auto",
    limits: XlsxLimits | None = None,
) -> XlsxInfo:
    """Read tab descriptors without parsing worksheet data."""
    lim_dict = _encode_limits(limits)
    max_in = lim_dict.get("maxInputBytes") if lim_dict else None
    opts_json = json.dumps({"limits": lim_dict}) if lim_dict is not None else None
    with _workbook_source(source, max_in, spool) as (kind, payload):
        raw = (
            _native._xlsx_inspect_file(payload, opts_json)
            if kind == "path"
            else _native._xlsx_inspect_bytes(payload, opts_json)
        )
    return _decode_info(raw)
