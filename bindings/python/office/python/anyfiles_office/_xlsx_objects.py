"""XLSX object, layout, property, option, and info bridge codecs."""

from __future__ import annotations

import base64
import json
import os
from datetime import datetime
from typing import Any, Mapping

from ._types import (
    XlsxChart,
    XlsxCoreProperties,
    XlsxImage,
    XlsxInfo,
    XlsxLayout,
    XlsxLinkedProperty,
    XlsxObject,
    XlsxPropertyNumber,
    XlsxRule,
    XlsxSeries,
    XlsxTable,
    XlsxTableColumn,
    XlsxWriteOptions,
)
from ._xlsx_codec import (
    _decode_link,
    _decode_run,
    _decode_value,
    _dict_to_camel,
    _dict_to_snake,
    _encode_link,
    _encode_run,
    _encode_scalar,
    _resolve_source,
    _snake_to_camel_key,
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
                error_bars=[_dict_to_snake(eb) for eb in s["errorBars"]]
                if "errorBars" in s
                else None,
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
