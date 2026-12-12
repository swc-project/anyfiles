from pathlib import Path

import pytest
import anyfiles_font as font

FIXTURE = Path(__file__).resolve().parents[4] / "crates/anyfiles_font/tests/fixtures/web.ttf"


def test_read_font_info_for_bitmap_only_face():
    info = font.read_font_info(FIXTURE.with_name("bitmap-only.ttf"))
    assert info.outline is None
    assert info.num_glyphs == 3
    assert info.units_per_em == 1000
    assert info.created == 3800000000
    assert "sbix" in info.tables
    assert font.read_font_info(FIXTURE).outline == "glyf"


def test_subset_from_snapshot():
    source = bytearray(FIXTURE.read_bytes())
    file = font.open_font(memoryview(source))
    source[:] = bytes(len(source))
    assert (file.format, file.face_count) == ("ttf", 1)
    face, = font.list_font_faces(file)
    assert face.postscript_name == "AnyfilesTest-Regular"
    info = font.read_font_info(file, face=face.postscript_name)
    assert info.created == 3800000000
    assert info.num_glyphs == 3
    with pytest.raises(AttributeError):
        info.num_glyphs = 2
    glyphs = font.read_font_glyphs(file, text="한한?")
    assert tuple(g.id for g in glyphs) == (2, 2, None)
    result = font.subset_font(file, text="한", format="woff2")
    assert isinstance(result, bytes)
    assert font.read_font_coverage(result).ranges == ((0xD55C, 0xD55C),)
    assert font.convert_font(FIXTURE, format="woff")[:4] == b"wOFF"


def test_error_types():
    with pytest.raises(font.FontParseError):
        font.read_font_info(b"")
    with pytest.raises(font.FontFaceError):
        font.read_font_info(FIXTURE, face=1)
    with pytest.raises(ValueError):
        font.subset_font(FIXTURE, text="A", features=["bad"])
    with pytest.raises(FileNotFoundError) as exc:
        font.open_font(FIXTURE.with_suffix(".missing"))
    assert exc.value.filename == str(FIXTURE.with_suffix(".missing"))


def test_collection_member_and_option_types():
    file = font.open_font(FIXTURE.with_name("pair.woff2"))
    assert (file.format, file.face_count) == ("woff2", 2)
    for collection in (True, False):
        converted = font.convert_font(file, format="sfnt", collection=collection)
        assert font.open_font(converted).face_count == (2 if collection else 1)
    with pytest.raises(ValueError):
        font.convert_font(file, format="sfnt", face=0, collection=True)
    info = font.read_font_info(file, face="AnyfilesTest-Second")
    assert info.format == "woff2"
    assert info.tables == tuple(sorted(info.tables))
    one = font.convert_font(file, face=1, format="sfnt")
    assert len(font.list_font_faces(one)) == 1
    with pytest.raises(TypeError):
        font.subset_font(file, glyph_ids=[False])
    with pytest.raises(TypeError):
        font.subset_font(file, text="A", axes=[])


def test_woff2_quality():
    low = font.convert_font(FIXTURE, format="woff2", woff2_quality=0)
    high = font.convert_font(FIXTURE, format="woff2", woff2_quality=11)
    assert low != high
    assert font.read_font_coverage(low) == font.read_font_coverage(high)
    assert font.open_font(font.subset_font(low, text="A", woff2_quality=1)).format == "woff2"
    with pytest.raises(TypeError):
        font.convert_font(FIXTURE, format="woff2", woff2_quality=True)
    with pytest.raises(ValueError):
        font.subset_font(low, text="A", woff2_quality=-1)
    with pytest.raises(ValueError):
        font.convert_font(FIXTURE, format="woff", woff2_quality=1)
