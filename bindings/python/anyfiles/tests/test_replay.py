import io

import pytest

import anyfiles


class Forward(io.BytesIO):
    def seekable(self):
        return False

    def seek(self, *args):
        raise io.UnsupportedOperation()

    def read(self, n=-1):
        return super().read(min(n, 7))


def test_replay_preserves_short_reads_and_borrows_the_source():
    data = b"%PDF-1.7\n" + bytes(100000)
    source = Forward(data)
    found = anyfiles.detect_stream(source, replay=True, families=["pdf"])
    assert found.result.format == "pdf"
    assert not found.complete
    assert 0 < source.tell() < len(data)
    with found.stream as stream:
        assert stream.read(2) + stream.read() == data
    assert not source.closed


def test_replay_short_and_empty_selection():
    short = anyfiles.detect_stream(Forward(b"abc"), replay=True)
    assert short.complete and short.result is None
    assert short.stream.read() == b"abc"
    source = Forward(b"abc")
    found = anyfiles.detect_stream(source, replay=True, families=[])
    assert source.tell() == 0 and not found.complete
    assert found.stream.read() == b"abc"
    with pytest.raises(TypeError):
        anyfiles.detect_stream(io.StringIO("abc"), replay=True)
