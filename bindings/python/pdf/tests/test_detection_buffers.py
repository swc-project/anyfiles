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
