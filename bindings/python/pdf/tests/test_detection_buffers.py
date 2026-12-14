import tracemalloc
from typing import Callable

import pytest

import anyfiles_pdf as api


def test_detection_buffers() -> None:
    data = b"%PDF-1.7\n"
    for detect in (api.is_pdf, api.detect_version):
        assert detect(bytearray(data)) == detect(data)
        assert detect(memoryview(b"skip" + data)[4:]) == detect(data)
        assert detect(memoryview(data)[::2]) == detect(data[::2])
        with pytest.raises(TypeError, match="bytes-like"):
            detect("text")


def _peak_allocation(call: Callable[[], object]) -> int:
    """Returns the most memory that `call` holds at once, in bytes."""
    tracemalloc.start()
    try:
        tracemalloc.reset_peak()
        before = tracemalloc.get_traced_memory()[0]
        call()
        return tracemalloc.get_traced_memory()[1] - before
    finally:
        tracemalloc.stop()


def _strided(data: bytes) -> memoryview:
    """Returns a non-contiguous view with the logical bytes of `data`."""
    backing = bytearray(2 * len(data))
    backing[::2] = data
    view = memoryview(backing)[::2]
    assert not view.c_contiguous
    return view


def test_detect_copies_only_the_header_prefix_of_a_strided_view() -> None:
    data = b"%PDF-1.7\n" + bytes(8 << 20)
    view = _strided(data)
    assert api.detect(view) == api.DetectedFormat()
    assert api.detect(view) == api.detect(data)
    assert _peak_allocation(lambda: api.detect(view)) < 1 << 20
    assert _peak_allocation(lambda: api.is_pdf(view)) < 1 << 20
    assert _peak_allocation(lambda: api.detect_version(view)) < 1 << 20
    assert api.detect_version(view) == "1.7"
    other = _strided(bytes(8 << 20))
    assert api.detect(other) is None
    assert _peak_allocation(lambda: api.detect(other)) < 1 << 20


@pytest.mark.parametrize("offset", [0, 1023, 1024, 1025, 1031, 1100])
def test_detect_keeps_the_header_search_boundary_for_every_layout(offset: int) -> None:
    data = bytes(offset) + b"%PDF-1.7\n" + bytes(4096)
    expected = api.detect(data)
    assert (expected is not None) == (offset < 1024)
    for buffer in (
        bytearray(data),
        memoryview(data),
        memoryview(b"x" + data)[1:],
        _strided(data),
    ):
        assert api.detect(buffer) == expected
        assert api.is_pdf(buffer) == (expected is not None)
        assert api.detect_version(buffer) == api.detect_version(data)
