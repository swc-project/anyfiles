import io

import pytest

import anyfiles_office as office


def test_direct_scan_options():
    book = office.XlsxWorkbook()
    book.add_sheet("First").set("A1", "other")
    sheet = book.add_sheet("Sales")
    sheet.set("A1", office.XlsxFormula(formula="1+1", cached=2))
    sheet.set("A3", "value")
    data = office.write_xlsx(book)
    options = {"sheet": "Sales", "formulas": "cached", "empty_rows": True}
    for kwargs in [options, {"options": options}, {"options": {"sheet": "Sales"}, "formulas": "cached", "empty_rows": True}]:
        with office.scan_xlsx_sheets(io.BytesIO(data), spool="disk", **kwargs) as sheets:
            result = [(s.tab["name"], [r.values for r in s.rows]) for s in sheets]
        assert result == [("Sales", [[2], [], ["value"]])]
    with office.scan_xlsx_sheets(data, options=options, range="A3:A3") as sheets:
        assert [r.values for r in next(sheets).rows] == [["value"]]
    assert "range" not in options


def test_duplicate_options_fail_before_reading():
    source = io.BytesIO(b"not a workbook")
    with pytest.raises(TypeError, match="duplicate scan option: empty_rows"):
        office.scan_xlsx_sheets(source, options={"empty_rows": True}, empty_rows=False)
    assert source.tell() == 0
