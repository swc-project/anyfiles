"""Comprehensive tests for the Python XLSX processing API."""

from __future__ import annotations

import base64
import io
import math
import tempfile
from datetime import date, datetime, time, timedelta, timezone
from decimal import Decimal
from fractions import Fraction
from pathlib import Path

from anyfiles_office import (
    XlsxChart,
    XlsxDataError,
    XlsxDataSheet,
    XlsxDeclareSheet,
    XlsxError,
    XlsxFormula,
    XlsxImage,
    XlsxLink,
    XlsxLookupError,
    XlsxNote,
    XlsxPropertyNumber,
    XlsxRichText,
    XlsxRowEvent,
    XlsxRule,
    XlsxRun,
    XlsxSeries,
    XlsxStreamChartSheet,
    XlsxTable,
    XlsxTableColumn,
    XlsxWorkbook,
    inspect_xlsx,
    read_xlsx,
    scan_xlsx_rows,
    scan_xlsx_shared_strings,
    scan_xlsx_sheets,
    stream_xlsx_events,
    stream_xlsx_rows,
    write_xlsx,
    write_xlsx_file,
    write_xlsx_stream,
)


def test_workbook_roundtrip_sources_and_inspect() -> None:
    wb = XlsxWorkbook()
    wb.apply_theme("office2023")
    wb.properties = {"title": "Py Report", "creator": "Alice"}
    wb.custom_properties = {"Rev": XlsxPropertyNumber("i4", 5), "Env": "prod"}
    s1 = wb.add_sheet("Summary")
    s2 = wb.add_sheet("Data")
    wb.active_tab = "Data"
    wb.selected_tabs = ["Summary", "Data"]

    s1.set("A1", "Hello")
    s2.write_rows(
        "A1",
        [
            ["Item", "Price", "Qty", "Total"],
            [
                XlsxRichText([XlsxRun("Widget ", {"bold": True}), XlsxRun("X")]),
                {"value": Decimal("19.50"), "style": {"number_format": "$#,##0.00"}},
                Fraction(8, 2),
                XlsxFormula("B2*C2", cached=78.0),
            ],
        ],
    )
    s2.set_link("A2", XlsxLink(target="https://example.com", tooltip="Site"))
    s2.set_note("D2", XlsxNote(author="Alice", text="Approved"))

    raw = write_xlsx(wb, options={"strings": "shared"})
    assert len(raw) > 0

    info = inspect_xlsx(raw)
    assert info.active_tab == "Data"
    assert len(info.tabs) == 2
    assert info.properties["title"] == "Py Report"
    assert info.custom_properties["Rev"] == 5

    # BinaryIO stream (must leave stream open!)
    buf = io.BytesIO(raw)
    wb2 = read_xlsx(buf)
    assert not buf.closed
    assert wb2.sheet("Data").get("B2", projection={"display_format": "excel"}) == "$19.50"
    assert wb2.sheet("Data").get("D2") == XlsxFormula("B2*C2", cached=78.0)
    assert wb2.sheet("Data").get("D2", projection={"formulas": "cached"}) == 78.0
    assert wb2.sheet("Data").get_link("A2") == XlsxLink(
        target="https://example.com", tooltip="Site"
    )
    note = wb2.sheet("Data").get_note("D2")
    assert note is not None and note.text == "Approved"

    # write_xlsx_stream
    with write_xlsx_stream(wb) as chunks:
        streamed = b"".join(chunks)
    assert read_xlsx(streamed).sheet("Summary").get("A1") == "Hello"

    # File roundtrip via Path
    with tempfile.TemporaryDirectory() as td:
        p = Path(td) / "out.xlsx"
        write_xlsx_file(p, wb)
        wb_file = read_xlsx(p)
        assert wb_file.sheet("Data").get("C2") == 4.0


def test_dates_records_coercions_and_scalar_matrix() -> None:
    wb = XlsxWorkbook()
    sh = wb.add_sheet("People")
    keys = sh.write_records(
        [
            {"name": "Alice", "age": 30, "joined": date(2024, 1, 15)},
            {"name": "Bob", "age": 25, "joined": datetime(2024, 6, 1, 9, 30, 0)},
        ],
        columns=[
            {"key": "name", "header": "Name", "width": 18},
            {"key": "age", "header": "Age"},
            {"key": "joined", "header": "Joined"},
        ],
    )
    assert keys == ["name", "age", "joined"]

    with sh.records({"aliases": {"Age": "years"}}) as cur:
        recs = list(cur)
    assert len(recs) == 2
    assert recs[0].values["Name"] == "Alice"
    assert recs[0].values["years"] == 30.0

    mat = sh.scalar_matrix({"range": "A2:C3"})
    assert mat[0][0] == "Alice"
    assert mat[0][1] == 30.0
    assert isinstance(mat[0][2], (date, datetime))

    # Time, timedelta, aware datetime rejection vs timezone="strip", large int guard
    sh2 = wb.add_sheet("Types")
    sh2.set("A1", time(14, 30, 0))
    sh2.set("B1", timedelta(hours=36))
    aware = datetime(2024, 1, 1, 12, 0, tzinfo=timezone.utc)
    try:
        sh2.write_rows("C1", [[aware]])
        raise AssertionError("expected aware datetime rejection")
    except XlsxDataError as exc:
        assert exc.code == "ERR_XLSX_VALUE"

    sh2.write_rows(
        "C1",
        [[aware, 1 << 60, float("nan"), "=XLOOKUP(A1,B1:B2,C1:C2)"]],
        coercion={
            "timezone": "strip",
            "large_integers": "round",
            "non_finite": "nativeError",
            "strings_to_formulas": True,
            "future_functions": "expand",
        },
    )
    assert sh2.get("E1") == XlsxError("#VALUE!")
    f = sh2.get("F1")
    assert isinstance(f, XlsxFormula) and "_xlfn.XLOOKUP" in f.formula


def test_objects_xml_escape_hatch_and_cached_values() -> None:
    wb = XlsxWorkbook()
    sh = wb.add_sheet("Report")
    sh.write_rows(
        "A1",
        [
            ["Region", "Sales"],
            ["North", 100],
            ["South", XlsxFormula("B2*2", cached=200.0)],
        ],
    )
    sh.put_object(
        XlsxTable(
            name="SalesTbl",
            range="A1:B3",
            columns=[
                XlsxTableColumn(name="Region"),
                XlsxTableColumn(name="Sales", total_function="sum"),
            ],
        )
    )
    sh.put_object(
        XlsxChart(
            name="SalesChart",
            type="column",
            anchor="D1:J14",
            series=[
                XlsxSeries(
                    name="Sales",
                    values="Report!$B$2:$B$3",
                    categories="Report!$A$2:$A$3",
                )
            ],
            style_index=10,
        )
    )
    sh.put_image(
        XlsxImage(
            name="Logo",
            anchor={"from_": {"cell": "D15"}, "width": 80, "height": 40},
            data=b"<svg xmlns='http://www.w3.org/2000/svg' width='80' height='40'/>",
            media_type="image/svg+xml",
        )
    )
    sh.put_object(
        XlsxRule(
            kind="validation",
            name="Pos",
            range="B2:B3",
            type="whole",
            operator="greaterThan",
            formulas=["0"],
        )
    )

    xml_chart = sh.xml("chart", "SalesChart")
    assert xml_chart.read("c:style/@val") == "10"
    xml_chart.set("c:style/@val", "22")
    assert xml_chart.read("c:style/@val") == "22"

    raw = write_xlsx(wb, options={"formulas": "cachedValues"})
    wb2 = read_xlsx(raw)
    assert wb2.sheet("Report").get("B3") == 200.0
    objs = wb2.sheet("Report").objects
    assert any(isinstance(o, XlsxChart) and o.style_index == 22 for o in objs)
    assert any(isinstance(o, XlsxImage) and o.media_type == "image/svg+xml" for o in objs)
    assert any(isinstance(o, XlsxTable) and o.name == "SalesTbl" for o in objs)


def test_streaming_writers_and_scanners() -> None:
    with stream_xlsx_rows(
        [
            XlsxDataSheet(
                name="Items",
                rows=[
                    [{"value": "Title", "column_span": 2, "span_borders": "copy"}],
                    ["A", 10],
                    ["B", 20],
                ],
                settings={
                    "name": "Items",
                    "finish": lambda last_row: {
                        "auto_filter": f"A1:B{last_row}",
                        "layout": {"freeze_rows": 1},
                    },
                },
            ),
            XlsxStreamChartSheet(
                name="ChartTab",
                chart=XlsxChart(
                    name="C1",
                    type="bar",
                    anchor="A1:H10",
                    series=[
                        XlsxSeries(
                            values="Items!$B$2:$B$3",
                            categories="Items!$A$2:$A$3",
                        )
                    ],
                ),
            ),
        ],
        options={"strings": "shared"},
    ) as cur:
        raw = b"".join(cur)

    with scan_xlsx_shared_strings(raw) as sst:
        entries = list(sst)
    assert any(e.text == "Title" for e in entries)

    with scan_xlsx_rows(raw, metadata=True) as rows_cur:
        rows = list(rows_cur)
    assert len(rows) == 3
    assert rows[2].values[1] == 20.0

    with scan_xlsx_sheets(raw) as sheets_cur:
        scanned = []
        for sh in sheets_cur:
            with sh.merge_ranges() as mr:
                merges = list(mr)
            scanned.append((sh.tab["name"], merges))
    assert scanned == [("Items", ["A1:B1"])]

    # stream_xlsx_events with dynamic declare
    with stream_xlsx_events(
        [{"name": "First"}],
        [
            XlsxRowEvent(sheet="First", row=["x", 1]),
            XlsxDeclareSheet(declare={"name": "Second"}),
            XlsxRowEvent(sheet="Second", row=["y", 2]),
        ],
    ) as ev_cur:
        ev_raw = b"".join(ev_cur)
    wb_ev = read_xlsx(ev_raw)
    assert wb_ev.sheet("First").get("B1") == 1.0
    assert wb_ev.sheet("Second").get("B1") == 2.0


def test_non_finite_formula_caches_are_rejected() -> None:
    wb = XlsxWorkbook()
    sheet = wb.add_sheet("Cache")
    for cached in (math.nan, math.inf, -math.inf):
        for write in (
            lambda c=cached: sheet.set("A1", XlsxFormula("1+1", cached=c)),
            lambda c=cached: sheet.write_rows("A1", [[XlsxFormula("1+1", cached=c)]]),
        ):
            try:
                write()
                raise AssertionError("expected a non-finite cache error")
            except XlsxDataError as exc:
                assert "must be finite" in str(exc)
    sheet.set("A1", XlsxFormula("1+1", cached=2.0))
    reread = read_xlsx(write_xlsx(wb))
    assert reread.sheet("Cache").get("A1") == XlsxFormula("1+1", cached=2.0)


def test_structured_errors() -> None:
    try:
        read_xlsx(b"")
        raise AssertionError("expected emptyInput error")
    except XlsxDataError as exc:
        assert exc.code == "ERR_XLSX_INVALID"
        assert exc.reason == "emptyInput"

    try:
        read_xlsx(b"not a zip")
        raise AssertionError("expected unsupportedFormat error")
    except XlsxDataError as exc:
        assert exc.code == "ERR_XLSX_UNSUPPORTED"
        assert exc.reason == "unsupportedFormat"

    wb = XlsxWorkbook()
    wb.add_sheet("Alpha")
    try:
        wb.sheet("Missing")
        raise AssertionError("expected lookup error")
    except XlsxLookupError as exc:
        assert exc.code == "ERR_XLSX_LOOKUP"
        assert exc.requested == "Missing"
        assert "Alpha" in exc.available

    try:
        read_xlsx("/nonexistent/path/missing.xlsx")
        raise AssertionError("expected FileNotFoundError")
    except FileNotFoundError as exc:
        assert exc.filename == "/nonexistent/path/missing.xlsx"

    _ = math.isfinite(1.0)


def test_rows_and_scan_rows_preserve_projection_when_overrides_omitted() -> None:
    wb = XlsxWorkbook()
    sh = wb.add_sheet("Proj")
    sh.set("A1", XlsxFormula(formula="1+1", cached=2.0))
    sh.set("A3", "after-blank")

    proj = {"formulas": "cached", "empty_rows": True}
    with sh.rows(projection=proj) as cur:
        rows = list(cur)
    assert [r.index for r in rows] == [1, 2, 3]
    assert rows[0].values == [2.0]
    assert rows[1].values == []
    assert rows[2].values == ["after-blank"]

    raw = write_xlsx(wb)
    with scan_xlsx_rows(raw, projection=proj) as scur:
        scanned = list(scur)
    assert [r.index for r in scanned] == [1, 2, 3]
    assert scanned[0].values == [2.0]
    assert scanned[1].values == []
    assert scanned[2].values == ["after-blank"]


def test_svg_image_preserves_fallback_png_across_roundtrip() -> None:
    custom_png = b"\x89PNG\r\n\x1a\nCUSTOM_FALLBACK_PNG_BYTES"
    wb = XlsxWorkbook()
    sh = wb.add_sheet("Img")
    sh.put_object(
        XlsxImage(
            name="VectorLogo",
            anchor={"from_": {"cell": "B2"}, "width": 64, "height": 32},
            data=b"<svg xmlns='http://www.w3.org/2000/svg' width='64' height='32'/>",
            media_type="image/svg+xml",
            fallback_png=custom_png,
        )
    )
    raw = write_xlsx(wb)
    wb2 = read_xlsx(raw)
    imgs = [o for o in wb2.sheet("Img").objects if isinstance(o, XlsxImage)]
    assert len(imgs) == 1
    assert imgs[0].fallback_png == custom_png

    # Re-putting the decoded image on another sheet must preserve its fallback PNG.
    sh2 = wb2.add_sheet("ImgCopy")
    sh2.put_object(imgs[0])
    raw2 = write_xlsx(wb2)
    wb3 = read_xlsx(raw2)
    copied = [o for o in wb3.sheet("ImgCopy").objects if isinstance(o, XlsxImage)]
    assert len(copied) == 1
    assert copied[0].fallback_png == custom_png


def test_write_records_retains_non_string_mapping_keys() -> None:
    wb = XlsxWorkbook()
    sh = wb.add_sheet("Recs")
    written_keys = sh.write_records([{1: "value", "name": "Alice"}])
    assert written_keys == ["1", "name"]
    assert sh.get("A1") == "1"
    assert sh.get("B1") == "name"
    assert sh.get("A2") == "value"
    assert sh.get("B2") == "Alice"


def _make_fake_pandas_modules():
    """Create a minimal fake pandas module tree capturing TextParser calls."""
    import types

    captured: dict[str, object] = {}

    class FakeTextParser:
        def __init__(self, data, **kwargs):
            if not data:
                raise ValueError("No columns to parse from file")
            captured["data"] = data
            captured["kwargs"] = kwargs

        def read(self, nrows=None):
            captured["read_nrows"] = nrows
            return {"data": captured["data"], "kwargs": captured["kwargs"]}

    pd_mod = types.ModuleType("pandas")
    pd_mod.isna = lambda v: v is None or (isinstance(v, float) and math.isnan(v))
    pd_mod.DataFrame = lambda data=None, columns=None: {
        "empty": True,
        "columns": list(columns) if columns is not None else [],
        "rows": list(data) if data is not None else [],
    }
    io_mod = types.ModuleType("pandas.io")
    parsers_mod = types.ModuleType("pandas.io.parsers")
    readers_mod = types.ModuleType("pandas.io.parsers.readers")
    readers_mod.TextParser = FakeTextParser
    pd_mod.io = io_mod
    io_mod.parsers = parsers_mod
    parsers_mod.readers = readers_mod
    modules = {
        "pandas": pd_mod,
        "pandas.io": io_mod,
        "pandas.io.parsers": parsers_mod,
        "pandas.io.parsers.readers": readers_mod,
    }
    return modules, captured


def test_pandas_to_frame_preserves_blank_row_positions() -> None:
    from unittest.mock import patch

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Gap")
    sh.write_rows("A1", [["Name", "Val"]])
    # Leave row 2 blank; write data in row 3.
    sh.write_rows("A3", [["Alice", 10]])

    modules, captured = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        sh.to_frame(skiprows=[1])
    assert captured["data"][0] == ["Name", "Val"]
    assert captured["data"][1] in ([], [None, None])
    assert captured["data"][2] == ["Alice", 10.0]

    raw = write_xlsx(wb)
    modules2, captured2 = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules2):
        with scan_xlsx_sheets(raw) as sheets_cur:
            for scanned in sheets_cur:
                scanned.to_frame(skiprows=[1])
    assert captured2["data"][0] == ["Name", "Val"]
    assert captured2["data"][1] in ([], [None, None])
    assert captured2["data"][2] == ["Alice", 10.0]


def test_pandas_to_frame_pads_ragged_rows() -> None:
    from unittest.mock import patch

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Ragged")
    sh.write_rows("A1", [["Name"], ["Alice", 10]])

    modules, captured = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        sh.to_frame()
    assert captured["data"] == [["Name", None], ["Alice", 10.0]]

    raw = write_xlsx(wb)
    modules2, captured2 = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules2):
        with scan_xlsx_sheets(raw) as sheets_cur:
            for scanned in sheets_cur:
                scanned.to_frame()
    assert captured2["data"] == [["Name", None], ["Alice", 10.0]]


def test_pandas_to_frame_disables_early_stop_with_comment_filter() -> None:
    from unittest.mock import patch

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Comments")
    sh.write_rows(
        "A1",
        [
            ["Name", "Val"],
            ["# comment row", None],
            ["Alice", 1],
            ["Bob", 2],
        ],
    )

    modules, captured = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        sh.to_frame(nrows=2, comment="#")
    assert len(captured["data"]) == 4
    assert captured["data"][3] == ["Bob", 2.0]
    assert captured["kwargs"]["comment"] == "#"
    assert captured["read_nrows"] == 2


def test_pandas_to_frame_converts_excel_usecols_string() -> None:
    from unittest.mock import patch

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Cols")
    sh.write_rows("A1", [["A", "B", "C", "D"], [1, 2, 3, 4]])

    modules, captured = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        sh.to_frame(usecols="A,C:D")
    assert captured["kwargs"]["usecols"] == [0, 2, 3]

    raw = write_xlsx(wb)
    modules2, captured2 = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules2):
        with scan_xlsx_sheets(raw) as sheets_cur:
            for scanned in sheets_cur:
                scanned.to_frame(usecols="b:c,AA")
    assert captured2["kwargs"]["usecols"] == [1, 2, 26]

    try:
        with patch.dict("sys.modules", modules):
            sh.to_frame(usecols="C:A")
        raise AssertionError("expected ValueError for reversed column range")
    except ValueError:
        pass


def test_pandas_to_frame_rejects_usecols_beyond_the_last_column() -> None:
    import time
    from unittest.mock import patch

    import pytest

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Cols")
    sh.write_rows("A1", [["A", "B", "C", "D"], [1, 2, 3, 4]])
    raw = write_xlsx(wb)

    modules, captured = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        # The boundary column XFD is valid, and a range may end there.
        sh.to_frame(usecols="XFD")
        assert captured["kwargs"]["usecols"] == [16383]
        sh.to_frame(usecols="XFC:XFD")
        assert captured["kwargs"]["usecols"] == [16382, 16383]

        started = time.monotonic()
        for spec in ("XFE", "A:XFE", "A:ZZZZZZZZZZZZZZZZZZZZZZZZ", "AAAA"):
            with pytest.raises(ValueError, match="out of bounds"):
                sh.to_frame(usecols=spec)
            with scan_xlsx_sheets(raw) as sheets_cur:
                for scanned in sheets_cur:
                    with pytest.raises(ValueError, match="out of bounds"):
                        scanned.to_frame(usecols=spec)
        assert time.monotonic() - started < 5
        with pytest.raises(ValueError):
            sh.to_frame(usecols="C:A")


class _FakeIndex:
    def __init__(self, values, names=None, name=None):
        self._values = list(values)
        self.name = name
        self.names = list(names) if names is not None else [name]

    def __len__(self):
        return len(self._values)

    def __getitem__(self, idx):
        return self._values[idx]

    def __iter__(self):
        return iter(self._values)


class _FakeSeries:
    def __init__(self, vals):
        self._vals = list(vals)

    def tolist(self):
        return list(self._vals)


class _FakeDataFrame:
    def __init__(self, columns, rows, index=None):
        self.columns = columns
        self._rows = [list(r) for r in rows]
        self.index = index if index is not None else _FakeIndex(range(len(self._rows)))

    def __getitem__(self, cols):
        col_list = list(self.columns)
        idxs = [col_list.index(c) for c in cols]
        return _FakeDataFrame(
            list(cols),
            [[r[i] for i in idxs] for r in self._rows],
            index=self.index,
        )

    def iterrows(self):
        for i, r in enumerate(self._rows):
            yield self.index[i], _FakeSeries(r)

    def itertuples(self, index=True, name="Pandas"):
        for i, r in enumerate(self._rows):
            yield ((self.index[i], *r) if index else tuple(r))


def test_pandas_write_frame_keeps_float_format_cells_numeric() -> None:
    from unittest.mock import patch

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Floats")
    df = _FakeDataFrame(["Price"], [[12.345], [12.3]])

    modules, _ = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        sh.write_frame(df, index=False, float_format="%.2f")

    assert sh.get("A2") == 12.35
    assert isinstance(sh.get("A2"), float)
    assert sh.get("A2", projection={"display_format": "excel"}) == "12.35"
    assert sh.get("A3") == 12.3
    assert isinstance(sh.get("A3"), float)
    assert sh.get("A3", projection={"display_format": "excel"}) == "12.30"


def test_pandas_write_frame_uses_itertuples_to_preserve_scalar_types() -> None:
    from unittest.mock import patch

    class _UpcastingIterrowsFrame(_FakeDataFrame):
        def iterrows(self):
            raise AssertionError("write_frame must not call iterrows(), which upcasts int+float rows")

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Types")
    df = _UpcastingIterrowsFrame(["BigInt", "Float"], [[9007199254740993, 1.5]])

    modules, _ = _make_fake_pandas_modules()
    try:
        with patch.dict("sys.modules", modules):
            sh.write_frame(df, index=False)
        raise AssertionError("expected large integer rejection without rounding coercion")
    except XlsxDataError as exc:
        assert exc.code == "ERR_XLSX_VALUE"

    with patch.dict("sys.modules", modules):
        sh.write_frame(df, index=False, coercion={"large_integers": "round"})
    assert sh.get("B2") == 1.5


class _FakeMultiIndex(_FakeIndex):
    def __init__(self, tuples, names=None):
        nlevels = len(tuples[0]) if tuples else 1
        super().__init__(tuples, names=names if names is not None else [None] * nlevels)
        self.nlevels = nlevels


def test_pandas_write_frame_preserves_multiindex_columns_and_merge_cells() -> None:
    from unittest.mock import patch

    cols = _FakeMultiIndex([("group", "a"), ("group", "b"), ("other", "c")])
    row_idx = _FakeMultiIndex([("r1", "x"), ("r1", "y")], names=["outer", "inner"])
    df = _FakeDataFrame(cols, [[1, 2, 3], [4, 5, 6]], index=row_idx)

    modules, _ = _make_fake_pandas_modules()

    # Default merge_cells=True merges both MultiIndex column headers and outer index spans.
    wb = XlsxWorkbook()
    sh = wb.add_sheet("Merged")
    with patch.dict("sys.modules", modules):
        sh.write_frame(df, index=False, merge_cells=True)
    assert sh.get("A1") == "group"
    assert sh.get("B1") is None
    assert sh.get("C1") == "other"
    assert sh.get("A2") == "a"
    assert sh.get("B2") == "b"
    assert sh.get("C2") == "c"
    assert sh.get("A3") == 1.0
    assert list(sh.merges) == ["A1:B1"]

    # merge_cells=False writes every level without creating merges.
    sh_unmerged = wb.add_sheet("Unmerged")
    with patch.dict("sys.modules", modules):
        sh_unmerged.write_frame(df, index=False, merge_cells=False)
    assert sh_unmerged.get("A1") == "group"
    assert sh_unmerged.get("B1") == "group"
    assert sh_unmerged.get("C1") == "other"
    assert sh_unmerged.get("A2") == "a"
    assert sh_unmerged.get("B2") == "b"
    assert list(sh_unmerged.merges) == []

    # With index=True, merge_cells=True merges outer row index and column headers;
    # merge_cells="columns" merges only column headers.
    sh_both = wb.add_sheet("Both")
    with patch.dict("sys.modules", modules):
        sh_both.write_frame(df, index=True, merge_cells=True)
    assert sh_both.get("C1") == "group"
    assert sh_both.get("A2") == "outer"
    assert sh_both.get("B2") == "inner"
    assert sh_both.get("A3") == "r1"
    assert sh_both.get("A4") is None
    assert set(sh_both.merges) == {"C1:D1", "A3:A4"}

    sh_cols_only = wb.add_sheet("ColsOnly")
    with patch.dict("sys.modules", modules):
        sh_cols_only.write_frame(df, index=True, merge_cells="columns")
    assert sh_cols_only.get("A3") == "r1"
    assert sh_cols_only.get("A4") == "r1"
    assert list(sh_cols_only.merges) == ["C1:D1"]


def test_pandas_write_frame_applies_zero_freeze_panes() -> None:
    from unittest.mock import patch

    modules, _ = _make_fake_pandas_modules()
    df = _FakeDataFrame(["A", "B"], [[1, 2]])
    wb = XlsxWorkbook()
    sh = wb.add_sheet("Freeze")
    sh.set_layout({"freeze_rows": 2, "freeze_columns": 3})

    with patch.dict("sys.modules", modules):
        sh.write_frame(df, index=False, freeze_panes=(1, 0))
    lay1 = sh.layout
    assert lay1.get("freeze_rows") == 1
    assert lay1.get("freeze_columns") == 0

    with patch.dict("sys.modules", modules):
        sh.write_frame(df, index=False, freeze_panes=(0, 0))
    lay2 = sh.layout
    assert lay2.get("freeze_rows") == 0
    assert lay2.get("freeze_columns") == 0

    wb2 = read_xlsx(write_xlsx(wb))
    lay3 = wb2.sheet("Freeze").layout
    assert not lay3.get("freeze_rows")
    assert not lay3.get("freeze_columns")


def test_pandas_to_frame_returns_empty_dataframe_for_empty_sheet() -> None:
    from unittest.mock import patch

    wb = XlsxWorkbook()
    sh = wb.add_sheet("Empty")

    modules, captured = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        df = sh.to_frame()
    assert df == {"empty": True, "columns": [], "rows": []}
    assert "data" not in captured

    with patch.dict("sys.modules", modules):
        df_named = sh.to_frame(names=["A", "B"])
    assert df_named == {"empty": True, "columns": ["A", "B"], "rows": []}

    raw = write_xlsx(wb)
    modules2, captured2 = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules2):
        with scan_xlsx_sheets(raw) as sheets_cur:
            for scanned in sheets_cur:
                df2 = scanned.to_frame()
    assert df2 == {"empty": True, "columns": [], "rows": []}
    assert "data" not in captured2


def test_pandas_to_frame_restores_merged_multiindex_header_labels() -> None:
    from unittest.mock import patch

    # 1. Round-trip write_frame(merge_cells=True) -> sheet.to_frame & scanned.to_frame
    cols = _FakeMultiIndex([("group", "a"), ("group", "b"), ("other", "c")])
    df = _FakeDataFrame(cols, [[1, 2, 3]])
    wb = XlsxWorkbook()
    sh = wb.add_sheet("MI")
    modules, captured = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules):
        sh.write_frame(df, index=False, merge_cells=True)
        sh.to_frame(header=[0, 1])
    assert captured["data"][0] == ["group", "group", "other"]
    assert captured["data"][1] == ["a", "b", "c"]

    raw = write_xlsx(wb)
    modules2, captured2 = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules2):
        with scan_xlsx_sheets(raw) as sheets_cur:
            for scanned in sheets_cur:
                scanned.to_frame(header=[0, 1])
    assert captured2["data"][0] == ["group", "group", "other"]
    assert captured2["data"][1] == ["a", "b", "c"]

    # 2. 3-level MultiIndex does not bleed sub-headers across parent group boundaries
    wb3 = XlsxWorkbook()
    sh3 = wb3.add_sheet("MI3")
    sh3.write_rows(
        "A1",
        [
            ["Title"],
            ["G1", None, None, "G2", None],
            ["S1", None, "S2", None, "S3"],
            ["a", "b", "c", "d", "e"],
            [1, 2, 3, 4, 5],
        ],
    )
    modules3, captured3 = _make_fake_pandas_modules()
    with patch.dict("sys.modules", modules3):
        sh3.to_frame(skiprows=1, header=[0, 1, 2])
    assert captured3["data"][1] == ["G1", "G1", "G1", "G2", "G2"]
    assert captured3["data"][2] == ["S1", "S1", "S2", None, "S3"]
    assert captured3["data"][3] == ["a", "b", "c", "d", "e"]


def test_sheet_views_expire_on_advance_and_close() -> None:
    import pytest

    book = XlsxWorkbook()
    for name in ("First", "Second"):
        sheet = book.add_sheet(name)
        sheet.write_rows("A1", [["name"], [name], ["end"]])
        sheet.merge("B1:C1")
    data = write_xlsx(book)
    with scan_xlsx_sheets(data) as cursor:
        first = next(cursor)
        second = next(cursor)
        for read in (lambda: next(first.rows), first.records, first.merge_ranges):
            with pytest.raises(XlsxDataError, match="expired"):
                read()
        assert next(second.rows).values[0] == "name"
        with pytest.raises(XlsxDataError, match="records after rows"):
            second.records()
        assert next(second.rows).values[0] == "Second"
    with pytest.raises(XlsxDataError, match="expired"):
        next(second.rows)
    with scan_xlsx_sheets(data) as cursor:
        first = next(cursor)
        assert list(first.merge_ranges()) == ["B1:C1"]
        with pytest.raises(XlsxDataError, match="rows after merges"):
            next(first.rows)


def test_scanned_records_retain_headers_and_defer_late_errors() -> None:
    import pytest

    book = XlsxWorkbook()
    sheet = book.add_sheet("Data")
    sheet.write_rows("A1", [["ignore"], ["id"], *[[i] for i in range(300)]])
    data = write_xlsx(book)
    with scan_xlsx_sheets(data) as sheets:
        records = next(sheets).records({"header_row": 2, "aliases": {"id": "key"}})
        assert [record.values["key"] for record in records] == list(range(300))
    with scan_xlsx_sheets(data, options={"limits": {"max_cells": 160}}) as sheets:
        records = next(sheets).records({"header_row": 2})
        assert next(records).values["id"] == 0
        with pytest.raises(XlsxDataError) as error:
            list(records)
        assert error.value.code == "ERR_XLSX_LIMIT"


def test_concurrent_reciprocal_copy_sheet_between_workbooks_completes() -> None:
    import threading

    first = XlsxWorkbook()
    first.add_sheet("Source").set("A1", "first")
    second = XlsxWorkbook()
    second.add_sheet("Source").set("A1", "second")
    rounds = 300
    barrier = threading.Barrier(2)
    errors: list[BaseException] = []

    def copy_all(target: XlsxWorkbook, source: XlsxWorkbook) -> None:
        try:
            barrier.wait(timeout=30)
            for i in range(rounds):
                target.copy_sheet(source.sheet("Source"), f"Copy{i}")
        except BaseException as exc:  # noqa: BLE001
            errors.append(exc)

    threads = [
        threading.Thread(target=copy_all, args=(first, second), daemon=True),
        threading.Thread(target=copy_all, args=(second, first), daemon=True),
    ]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(timeout=60)
    assert not any(thread.is_alive() for thread in threads), "reciprocal copies deadlocked"
    assert not errors
    assert first.sheet("Copy0").get("A1") == "second"
    assert second.sheet("Copy0").get("A1") == "first"
    assert first.sheet(f"Copy{rounds - 1}").get("A1") == "second"
    assert second.sheet(f"Copy{rounds - 1}").get("A1") == "first"
    assert first.sheet("Source").get("A1") == "first"
    assert second.sheet("Source").get("A1") == "second"

    # Same-workbook and single-threaded cross-workbook copies keep working.
    first.copy_sheet(first.sheet("Source"), "Same")
    assert first.sheet("Same").get("A1") == "first"


def test_put_image_source_override_preserves_fallback_png() -> None:
    svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'><rect width='1' height='1' fill='red'/></svg>"
    png = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="
    )

    def saved_fallback(put: str) -> bytes | None:
        book = XlsxWorkbook()
        sheet = book.add_sheet("Img")
        image = XlsxImage(
            name="Logo",
            anchor="B2",
            data=svg,
            media_type="image/svg+xml",
            alt="logo",
            fallback_png=png if put != "no-fallback" else None,
        )
        if put == "object":
            sheet.put_object(image)
        else:
            sheet.put_image(image, source=svg)
        saved = [
            o for o in read_xlsx(write_xlsx(book)).sheet("Img").objects if isinstance(o, XlsxImage)
        ]
        assert len(saved) == 1
        assert saved[0].alt == "logo"
        return saved[0].fallback_png

    assert saved_fallback("object") == png
    assert saved_fallback("source") == png
    placeholder = saved_fallback("no-fallback")
    assert placeholder is not None and placeholder != png


def test_write_records_reads_attributes_with_explicit_keys() -> None:
    from dataclasses import dataclass

    @dataclass
    class Person:
        name: str
        age: int

    book = XlsxWorkbook()
    sheet = book.add_sheet("People")
    keys = sheet.write_records([Person("Ada", 36), Person("Bob", 25)], keys=["name", "age"])
    assert keys == ["name", "age"]
    assert [sheet.get(a) for a in ("A1", "B1")] == ["name", "age"]
    assert [sheet.get(a) for a in ("A2", "B2")] == ["Ada", 36]
    assert [sheet.get(a) for a in ("A3", "B3")] == ["Bob", 25]

    # Without a header, both records are data rows, and duplicate keys collapse.
    plain = book.add_sheet("Plain")
    keys = plain.write_records(
        [Person("Ada", 36), Person("Bob", 25)], keys=["age", "name", "age"], header=False
    )
    assert keys == ["age", "name"]
    assert [plain.get(a) for a in ("A1", "B1")] == [36, "Ada"]
    assert [plain.get(a) for a in ("A2", "B2")] == [25, "Bob"]

    # Mappings keep their behavior, and a missing key stays skipped.
    mapped = book.add_sheet("Mapped")
    mapped.set("B1", "keep")
    mapped.write_records(
        [{"name": "Ada"}], keys=["name", "age"], header=False, start="A1"
    )
    assert mapped.get("A1") == "Ada"
    assert mapped.get("B1") == "keep"

    # A key that is not an attribute is skipped, and `columns` still reads attributes.
    skipped = book.add_sheet("Skipped")
    skipped.set("B1", "keep")
    skipped.write_records(
        [Person("Ada", 36)], keys=["name", "missing"], header=False, start="A1"
    )
    assert skipped.get("A1") == "Ada"
    assert skipped.get("B1") == "keep"
    cols = book.add_sheet("Cols")
    cols.write_records([Person("Ada", 36)], columns=[{"key": "name"}], header=False)
    assert cols.get("A1") == "Ada"


def test_write_records_places_column_widths_at_the_start_column() -> None:
    for start in ("$C$5", "C5", "$C5", "C$5", "c5", (5, 3)):
        book = XlsxWorkbook()
        sheet = book.add_sheet("Data")
        sheet.write_records(
            [{"name": "Ada", "age": 36}],
            start=start,
            header=False,
            columns=[
                {"key": "name", "width": 24},
                {"key": "age", "width": 12},
            ],
        )
        assert sheet.get("C5") == "Ada", start
        assert sheet.axis("column", 1).get("size") is None, start
        assert sheet.axis("column", 3)["size"] == 24, start
        assert sheet.axis("column", 4)["size"] == 12, start
