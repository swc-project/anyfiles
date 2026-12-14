import array as array_module
import tracemalloc
from typing import Callable

import pytest

import anyfiles_video as api


def test_detection_buffers() -> None:
    data = b"%PDF-1.7\n"
    for detect in (api.detect, api.detect_prefix_len):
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


def _mp4(ftyp_size: int = 24, payload: int = 0) -> bytes:
    ftyp = ftyp_size.to_bytes(4, "big") + b"ftypisom\0\0\x02\0isomiso2"
    return ftyp.ljust(ftyp_size, b"\0") + bytes(payload)


def test_detection_copies_only_the_prefix_of_large_buffers() -> None:
    size = 16 << 20
    data = bytearray(_mp4(payload=size))
    views = {
        "bytearray": data,
        "memoryview": memoryview(data),
        "slice": memoryview(data)[1:],
    }
    expected = api.detect(bytes(data))
    assert expected is not None and expected.format == "mp4"
    assert api.detect_prefix_len(bytes(data)) == 581
    assert api.detect(views["slice"]) is None
    for name in ("bytearray", "memoryview"):
        assert api.detect(views[name]) == expected
        assert api.detect_prefix_len(views[name]) == 581
        assert _peak_allocation(lambda: api.detect(views[name])) < 1 << 20, name
        assert _peak_allocation(lambda: api.detect_prefix_len(views[name])) < 1 << 20, name
    # A strided view of the same logical bytes.
    backing = bytearray(2 * len(data))
    backing[::2] = data
    strided = memoryview(backing)[::2]
    assert not strided.c_contiguous
    assert api.detect(strided) == expected
    assert _peak_allocation(lambda: api.detect(strided)) < 1 << 20


def test_detection_reads_a_long_ftyp_box_of_a_buffer() -> None:
    data = _mp4(ftyp_size=5000, payload=1 << 20)
    prefix_len = api.detect_prefix_len(data)
    assert prefix_len == 5008
    for buffer in (bytearray(data), memoryview(data), memoryview(bytearray(data))):
        assert api.detect_prefix_len(buffer) == prefix_len
        assert api.detect(buffer) == api.detect(data)
        assert _peak_allocation(lambda: api.detect_prefix_len(buffer)) < 64 << 10


def test_detection_of_short_and_unknown_buffers() -> None:
    for data in (b"", b"\0\0\0\x18ft", bytes(1 << 20)):
        for buffer in (bytearray(data), memoryview(data), memoryview(bytearray(data))):
            assert api.detect(buffer) == api.detect(data)
            assert api.detect_prefix_len(buffer) == api.detect_prefix_len(data)
    assert api.detect(memoryview(bytes(1 << 20))) is None
    # Views with more than one item per element or dimension keep working.
    array = memoryview(array_module.array("I", [0x18000000, 0x70797466]))
    assert api.detect(array) == api.detect(array.tobytes())
    matrix = memoryview(bytearray(_mp4())).cast("B", shape=[2, 12])
    assert api.detect(matrix) == api.detect(_mp4())
    assert api.detect_prefix_len(matrix) == api.detect_prefix_len(_mp4())
