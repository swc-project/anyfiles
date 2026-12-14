import io
import tracemalloc

import pytest

import anyfiles_office as office


def _workbook() -> bytes:
    book = office.XlsxWorkbook()
    book.add_sheet("One").set("A1", "original")
    return office.write_xlsx(book, options={"strings": "shared"})


def _read(data):
    return office.read_xlsx(data).sheet(0).get("A1")


def _scan(scan):
    def run(data, **kwargs):
        with scan(data, **kwargs) as cursor:
            return next(cursor)

    return run


READERS = {
    "read_xlsx": office.read_xlsx,
    "inspect_xlsx": office.inspect_xlsx,
    "scan_xlsx_shared_strings": _scan(office.scan_xlsx_shared_strings),
    "scan_xlsx_rows": _scan(office.scan_xlsx_rows),
    "scan_xlsx_sheets": _scan(office.scan_xlsx_sheets),
}
VIEWS = {"bytearray": bytearray, "memoryview": lambda data: memoryview(bytearray(data))}


@pytest.mark.parametrize("view", VIEWS)
@pytest.mark.parametrize("name", READERS)
def test_oversized_buffer_is_rejected_without_a_copy(name, view):
    # The buffer is larger than the limit, and larger than every other
    # allocation of the call, so a copy of it shows in the peak.
    size = 4 << 20
    source = VIEWS[view](bytes(size))
    limits = office.XlsxLimits(max_input_bytes=1 << 20)
    tracemalloc.start()
    try:
        with pytest.raises(office.XlsxDataError) as error:
            READERS[name](source, limits=limits)
        _, peak = tracemalloc.get_traced_memory()
    finally:
        tracemalloc.stop()
    assert error.value.code == "ERR_XLSX_LIMIT"
    assert peak < size // 2


@pytest.mark.parametrize("view", VIEWS)
@pytest.mark.parametrize("name", READERS)
def test_buffer_over_the_limit_by_one_byte_is_rejected(name, view):
    data = _workbook()
    source = VIEWS[view](data)
    with pytest.raises(office.XlsxDataError) as error:
        READERS[name](source, limits=office.XlsxLimits(max_input_bytes=len(data) - 1))
    assert error.value.code == "ERR_XLSX_LIMIT"
    READERS[name](source, limits=office.XlsxLimits(max_input_bytes=len(data)))


def test_memoryview_limit_counts_bytes_not_items():
    data = _workbook()
    padded = data + bytes(len(data) % 4 and 4 - len(data) % 4)
    items = memoryview(bytearray(padded)).cast("B").cast("I")
    assert len(items) < len(padded)
    with pytest.raises(office.XlsxDataError) as error:
        office.inspect_xlsx(items, limits=office.XlsxLimits(max_input_bytes=len(padded) - 1))
    assert error.value.code == "ERR_XLSX_LIMIT"


@pytest.mark.parametrize("view", [bytes, *VIEWS.values()])
def test_buffers_within_the_limit_give_the_same_result(view):
    data = _workbook()
    limits = office.XlsxLimits(max_input_bytes=len(data))
    assert office.read_xlsx(view(data), limits=limits).sheet(0).get("A1") == "original"
    assert office.inspect_xlsx(view(data), limits=limits).tabs[0]["name"] == "One"
    assert _scan(office.scan_xlsx_shared_strings)(view(data), limits=limits).text == "original"
    assert _scan(office.scan_xlsx_rows)(view(data), limits=limits).values[0] == "original"
    assert _scan(office.scan_xlsx_sheets)(view(data), limits=limits).tab["name"] == "One"


def test_streams_keep_their_limit_behavior():
    data = _workbook()
    limits = office.XlsxLimits(max_input_bytes=len(data) - 1)
    with pytest.raises(office.XlsxDataError) as error:
        office.inspect_xlsx(io.BytesIO(data), limits=limits)
    assert error.value.code == "ERR_XLSX_LIMIT"
    assert office.inspect_xlsx(io.BytesIO(data), limits=office.XlsxLimits(max_input_bytes=len(data)))
