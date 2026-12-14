import io
import math

import pytest

import anyfiles_office as office


def _workbook() -> bytes:
    book = office.XlsxWorkbook()
    book.add_sheet("One").set("A1", "original")
    return office.write_xlsx(book, options={"strings": "shared"})


class _Counting(io.BytesIO):
    """A stream that counts the calls of `read`."""

    def __init__(self, data: bytes) -> None:
        super().__init__(data)
        self.reads = 0

    def read(self, size=-1):
        self.reads += 1
        return super().read(min(size, 512) if size and size > 0 else size)


def _first(scan):
    def run(source, **kwargs):
        with scan(source, **kwargs) as cursor:
            return next(cursor)

    return run


READERS = {
    "read_xlsx": office.read_xlsx,
    "inspect_xlsx": office.inspect_xlsx,
    "scan_xlsx_shared_strings": _first(office.scan_xlsx_shared_strings),
    "scan_xlsx_rows": _first(office.scan_xlsx_rows),
    "scan_xlsx_sheets": _first(office.scan_xlsx_sheets),
}
INVALID = [math.inf, -math.inf, math.nan, -1, 2.5, 1 << 64]


@pytest.mark.parametrize("spool", ["memory", "auto", "disk"])
@pytest.mark.parametrize("value", INVALID, ids=repr)
@pytest.mark.parametrize("name", READERS)
def test_invalid_input_limit_is_rejected_before_the_stream_is_read(name, value, spool):
    stream = _Counting(_workbook())
    with pytest.raises(ValueError, match="max_input_bytes"):
        READERS[name](stream, spool=spool, limits=office.XlsxLimits(max_input_bytes=value))
    assert stream.reads == 0


@pytest.mark.parametrize("field", ["max_input_bytes", "max_expanded_bytes", "max_cells"])
@pytest.mark.parametrize("value", [math.inf, math.nan, -1, 2.5])
def test_every_limit_is_checked(field, value):
    with pytest.raises(ValueError, match=field):
        office.inspect_xlsx(_workbook(), limits=office.XlsxLimits(**{field: value}))


def test_limit_type_is_checked():
    for value in ("10", True, [1]):
        with pytest.raises(TypeError, match="max_input_bytes"):
            office.inspect_xlsx(_workbook(), limits=office.XlsxLimits(max_input_bytes=value))


@pytest.mark.parametrize("spool", ["memory", "auto", "disk"])
@pytest.mark.parametrize("name", READERS)
def test_finite_limit_still_rejects_early(name, spool):
    data = _workbook()
    stream = _Counting(data)
    with pytest.raises(office.XlsxDataError) as error:
        READERS[name](stream, spool=spool, limits=office.XlsxLimits(max_input_bytes=600))
    assert error.value.code == "ERR_XLSX_LIMIT"
    if spool != "memory":
        assert stream.reads < len(data) // 512


@pytest.mark.parametrize("spool", ["memory", "auto", "disk"])
def test_results_below_a_finite_limit_are_unchanged(spool):
    data = _workbook()
    for limit in (len(data), float(len(data))):
        limits = office.XlsxLimits(max_input_bytes=limit)
        assert office.read_xlsx(io.BytesIO(data), spool=spool, limits=limits).sheet(0).get("A1") == "original"
        assert office.inspect_xlsx(io.BytesIO(data), spool=spool, limits=limits).tabs[0]["name"] == "One"
        assert _first(office.scan_xlsx_rows)(io.BytesIO(data), spool=spool, limits=limits).values[0] == "original"
