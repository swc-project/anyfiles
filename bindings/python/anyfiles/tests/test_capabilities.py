from types import ModuleType, SimpleNamespace

from anyfiles import SUPPORTED_FORMATS, format_capabilities


def test_query_the_processor():
    assert len({f.format for f in SUPPORTED_FORMATS}) == len(SUPPORTED_FORMATS)
    archive = ModuleType("archive")
    archive.supported_formats = lambda: ["zip", "gzip"]
    archive.open_archive = lambda: None
    gzip = format_capabilities(archive, "gzip")
    assert gzip.detect and not gzip.read_info and not gzip.sources
    tar = format_capabilities(archive, "tar.gz")
    assert not tar.detect and tar.create and "range" in tar.sources
    assert format_capabilities(archive, "unknown") is None
    assert format_capabilities(archive, "xlsx") is None
    audio = ModuleType("audio")
    audio.supported_formats = lambda: ["aac"]
    audio.FORMAT_SUPPORT = (SimpleNamespace(format="aac", read_info=False),)
    assert not format_capabilities(audio, "aac").read_info
    audio.FORMAT_SUPPORT = (SimpleNamespace(format="aac", read_info=True),)
    assert format_capabilities(audio, "aac").read_info
    office = ModuleType("office")
    office.supported_formats = lambda: ["xlsx", "docx"]
    office.read_xlsx = lambda: None
    assert format_capabilities(office, "xlsx").stream_output == "buffered"
    assert not format_capabilities(office, "docx").edit
