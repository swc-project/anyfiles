import random

import pytest

import anyformat_core

PNG = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
M4A = b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42"
MP4 = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2"
PDF = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"


def test_detects_png() -> None:
    result = anyformat_core.detect(PNG)
    assert result is not None
    assert result.family == "image"
    assert result.format == "png"
    assert result.mime_type == "image/png"
    assert result.extensions == ("png",)


def test_detects_m4a_as_audio_and_mp4_as_video() -> None:
    m4a = anyformat_core.detect(M4A)
    assert m4a is not None
    assert (m4a.family, m4a.format) == ("audio", "m4a")
    mp4 = anyformat_core.detect(MP4)
    assert mp4 is not None
    assert (mp4.family, mp4.format) == ("video", "mp4")


def test_detects_pdf() -> None:
    result = anyformat_core.detect(PDF)
    assert result is not None
    assert result.family == "pdf"
    assert result.format == "pdf"
    assert result.mime_type == "application/pdf"
    assert result.extensions == ("pdf",)


def test_detects_a_format_of_each_family() -> None:
    samples = [
        ("font", "woff2", b"wOF2OTTO"),
        ("office", "rtf", b"{\\rtf1\\ansi"),
        ("image", "jpeg", b"\xff\xd8\xff\xe0\0\x10JFIF\0"),
    ]
    for family, format, data in samples:
        result = anyformat_core.detect(data)
        assert result is not None
        assert (result.family, result.format) == (family, format)
    jpeg = anyformat_core.detect(b"\xff\xd8\xff")
    assert jpeg is not None
    assert jpeg.extensions == ("jpg", "jpeg")


def test_accepts_bytes_like_objects() -> None:
    for data in (bytearray(PNG), memoryview(PNG)):
        result = anyformat_core.detect(data)
        assert result is not None
        assert result.format == "png"


def test_results_compare_by_value() -> None:
    assert anyformat_core.detect(PNG) == anyformat_core.detect(PNG)
    assert hash(anyformat_core.detect(PNG)) == hash(anyformat_core.detect(PNG))
    assert repr(anyformat_core.detect(PNG)) == (
        "DetectedFile(family='image', format='png', mime_type='image/png', extensions=('png',))"
    )


def test_returns_none_for_unknown_data() -> None:
    assert anyformat_core.detect(b"plain text") is None
    assert anyformat_core.detect(b"") is None
    # 16 bytes from a fixed seed, so that the test is repeatable.
    assert anyformat_core.detect(random.Random(29).randbytes(16)) is None


def test_limits_the_detection_to_the_families() -> None:
    assert anyformat_core.detect(PNG, families=["audio"]) is None
    assert anyformat_core.detect(PNG, families=[]) is None
    result = anyformat_core.detect(PNG, families=("audio", "image"))
    assert result is not None
    assert result.format == "png"
    assert anyformat_core.detect(PNG, families=None) == anyformat_core.detect(PNG)


def test_rejects_arguments_of_a_wrong_type() -> None:
    with pytest.raises(TypeError):
        anyformat_core.detect("text")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyformat_core.detect(PNG, families="image")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyformat_core.detect(PNG, ["image"])  # type: ignore[misc]
    with pytest.raises(ValueError, match="unknown family 'zip'"):
        anyformat_core.detect(PNG, families=["zip"])  # type: ignore[list-item]


def test_lists_the_formats_of_every_family() -> None:
    formats = anyformat_core.SUPPORTED_FORMATS
    assert isinstance(formats, tuple)
    assert list(dict.fromkeys(format.family for format in formats)) == [
        "image",
        "video",
        "audio",
        "font",
        "pdf",
        "office",
    ]
    assert formats[0] == anyformat_core.detect(PNG)
    assert any(format.family == "pdf" and format.format == "pdf" for format in formats)
    for format in formats:
        assert format.extensions
    keys = [(format.family, format.format) for format in formats]
    assert len(set(keys)) == len(keys)


def test_returns_an_entry_of_supported_formats() -> None:
    for data in (PNG, M4A, MP4, PDF):
        result = anyformat_core.detect(data)
        assert result in anyformat_core.SUPPORTED_FORMATS
