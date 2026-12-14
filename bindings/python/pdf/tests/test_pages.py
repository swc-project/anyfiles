"""Tests of the page functions of anyfiles_pdf."""

import errno
import hashlib
import io
import mmap
import os
import re
import struct
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Dict, Iterator, List, Optional, Sequence, Tuple

import pytest

import anyfiles_pdf
from anyfiles_pdf import (
    PageIndexError,
    PageSelectionItem,
    PdfError,
    PdfInfo,
    PdfPageInfo,
    PdfParseError,
    PdfPart,
    PdfPasswordError,
    PdfRect,
    UnsupportedPdfError,
)

# ---------------------------------------------------------------------------
# PDF files for the tests
# ---------------------------------------------------------------------------


def build_pdf(objects: Dict[int, bytes], trailer: str = "/Root 1 0 R", version: str = "1.7") -> bytes:
    """Writes a PDF file with a classic cross-reference table."""
    out = bytearray(b"%PDF-" + version.encode() + b"\n%\xe2\xe3\xcf\xd3\n")
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += b"%d 0 obj\n" % number + objects[number] + b"\nendobj\n"
    size = max(objects) + 1
    xref = len(out)
    out += b"xref\n0 %d\n" % size
    for number in range(size):
        if number in offsets:
            out += b"%010d 00000 n \n" % offsets[number]
        else:
            out += b"0000000000 65535 f \n"
    out += b"trailer\n<< /Size %d " % size + trailer.encode() + b" >>\nstartxref\n%d\n%%%%EOF\n" % xref
    return bytes(out)


def stream(data: bytes) -> bytes:
    return b"<< /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"


def make_pdf(
    sizes: Sequence[Tuple[int, int]] = ((612, 792), (612, 792), (612, 792)),
    rotations: Optional[Sequence[int]] = None,
    contents: bool = True,
    tag: str = "doc",
    extra_page: str = "",
    version: str = "1.7",
) -> bytes:
    """Makes a document with one page for each size. When `contents` is
    true, each page has a content stream with the text `<tag>-page-<i>`."""
    count = len(sizes)
    objects: Dict[int, bytes] = {1: b"<< /Type /Catalog /Pages 2 0 R >>"}
    page_numbers = [3 + 2 * i for i in range(count)]
    kids = " ".join("%d 0 R" % n for n in page_numbers)
    objects[2] = ("<< /Type /Pages /Kids [%s] /Count %d >>" % (kids, count)).encode()
    for i, (width, height) in enumerate(sizes):
        number = page_numbers[i]
        entries = "/Type /Page /Parent 2 0 R /MediaBox [0 0 %d %d]" % (width, height)
        if rotations is not None:
            entries += " /Rotate %d" % rotations[i]
        if contents:
            entries += " /Contents %d 0 R" % (number + 1)
            objects[number + 1] = stream(("%% %s-page-%d\n" % (tag, i)).encode())
        entries += extra_page
        objects[number] = ("<< %s >>" % entries).encode()
    return build_pdf(objects, version=version)


def empty_pdf() -> bytes:
    """A document with no pages, as `qpdf --empty` makes it."""
    return build_pdf(
        {
            1: b"<< /Type /Catalog /Pages 2 0 R >>",
            2: b"<< /Type /Pages /Kids [] /Count 0 >>",
        }
    )


def outlined_pdf() -> bytes:
    """A two-page document with an outline item for each page."""
    return build_pdf(
        {
            1: b"<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>",
            2: b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            4: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            5: b"<< /Type /Outlines /First 6 0 R /Last 7 0 R /Count 2 >>",
            6: b"<< /Title (Chapter One) /Parent 5 0 R /Next 7 0 R /Dest [3 0 R /Fit] >>",
            7: b"<< /Title (Chapter Two) /Parent 5 0 R /Prev 6 0 R /Dest [4 0 R /Fit] >>",
        }
    )


_PAD = bytes.fromhex("28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A")


def _rc4(key: bytes, data: bytes) -> bytes:
    s = list(range(256))
    j = 0
    for i in range(256):
        j = (j + s[i] + key[i % len(key)]) % 256
        s[i], s[j] = s[j], s[i]
    i = j = 0
    out = bytearray()
    for byte in data:
        i = (i + 1) % 256
        j = (j + s[i]) % 256
        s[i], s[j] = s[j], s[i]
        out.append(byte ^ s[(s[i] + s[j]) % 256])
    return bytes(out)


def _md5(data: bytes) -> bytes:
    return hashlib.md5(data, usedforsecurity=False).digest()


def encrypted_pdf(user: bytes = b"user", owner: bytes = b"owner", pages: int = 2) -> bytes:
    """A document encrypted with the standard security handler, revision 2
    (RC4, 40 bits). The objects have no strings or streams, so only the
    encryption dictionary needs the key."""
    file_id = bytes(range(16))
    permissions = -4
    o_entry = _rc4(_md5((owner + _PAD)[:32])[:5], (user + _PAD)[:32])
    key = _md5((user + _PAD)[:32] + o_entry + struct.pack("<i", permissions) + file_id)[:5]
    u_entry = _rc4(key, _PAD)
    kids = " ".join("%d 0 R" % (3 + i) for i in range(pages))
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: ("<< /Type /Pages /Kids [%s] /Count %d >>" % (kids, pages)).encode(),
    }
    for i in range(pages):
        objects[3 + i] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"
    encrypt = 3 + pages
    objects[encrypt] = b"<< /Filter /Standard /V 1 /R 2 /O <%s> /U <%s> /P %d >>" % (
        o_entry.hex().encode(),
        u_entry.hex().encode(),
        permissions,
    )
    hex_id = file_id.hex()
    return build_pdf(
        objects,
        trailer="/Root 1 0 R /Encrypt %d 0 R /ID [<%s> <%s>]" % (encrypt, hex_id, hex_id),
        version="1.4",
    )


def page_count(data: bytes) -> int:
    return anyfiles_pdf.read_pdf_info(data).page_count


def page_tags(data: bytes) -> List[str]:
    """Returns the content marker of each page of `data`, in page order. The
    writer copies the content streams byte for byte, and with
    `object_streams=False` they stay readable in the file."""
    # Rewrite without object streams so that the markers can be found, and
    # order them by the page order: split the document into single pages.
    tags = []
    for page in anyfiles_pdf.split_pdf(data, object_streams=False):
        found = re.findall(rb"% ([a-z0-9]+-page-\d+)", page)
        tags.append(found[0].decode() if found else "")
    return tags


class Index:
    """An object with `__index__`, as a NumPy integer has."""

    def __init__(self, value: int) -> None:
        self.value = value

    def __index__(self) -> int:
        return self.value


DOC = make_pdf()
LANDSCAPE = make_pdf(((612, 792), (792, 612), (612, 792), (842, 595)), tag="land")


# ---------------------------------------------------------------------------
# read_pdf_info and the result classes
# ---------------------------------------------------------------------------


def test_read_pdf_summary(tmp_path: Path) -> None:
    data = build_pdf({
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Kids [] /Count 0 >>",
        3: b"<< /Title (Summary) /Author (Sam) >>",
    }, "/Root 1 0 R /Info 3 0 R")
    path = tmp_path / "summary.pdf"
    path.write_bytes(data)
    info = anyfiles_pdf.read_pdf_summary(path)
    assert info == anyfiles_pdf.read_pdf_summary(memoryview(data))
    assert info.page_count == 0 and not hasattr(info, "pages")
    assert info.title == "Summary" and info.author == "Sam" and info.keywords is None
    with pytest.raises(anyfiles_pdf.PdfPasswordError):
        anyfiles_pdf.read_pdf_summary(encrypted_pdf())
    assert anyfiles_pdf.read_pdf_summary(encrypted_pdf(), password="user").encrypted


def test_read_pdf_info() -> None:
    data = make_pdf(((612, 792), (792, 612)), rotations=(0, 90))
    info = anyfiles_pdf.read_pdf_info(data)
    assert isinstance(info, PdfInfo)
    assert info.version == "1.7"
    assert info.page_count == 2
    assert len(info.pages) == 2
    assert not info.encrypted
    assert not info.repaired
    first, second = info.pages
    assert isinstance(first, PdfPageInfo)
    assert (first.width, first.height, first.rotation) == (612.0, 792.0, 0)
    # The size as a viewer shows it: after the rotation.
    assert (second.width, second.height, second.rotation) == (612.0, 792.0, 90)
    assert isinstance(second.rotation, int)
    assert first.media_box == PdfRect_of(0, 0, 612, 792)
    assert first.crop_box == first.media_box
    assert first.bleed_box == first.trim_box == first.art_box == first.crop_box
    assert first.user_unit == 1.0
    assert first.defined_boxes == frozenset({"media"})
    assert isinstance(first.defined_boxes, frozenset)


def PdfRect_of(x: float, y: float, width: float, height: float) -> PdfRect:
    """Reads a `PdfRect` from a page with the media box [x y x+w y+h]: the
    class has no constructor."""
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        3: ("<< /Type /Page /Parent 2 0 R /MediaBox [%r %r %r %r] >>" % (x, y, x + width, y + height)).encode(),
    }
    return anyfiles_pdf.read_pdf_info(build_pdf(objects)).pages[0].media_box


def test_page_boxes() -> None:
    data = make_pdf(
        ((600, 800),),
        extra_page=" /CropBox [10 10 590 790] /TrimBox [20 20 580 780] /UserUnit 2",
    )
    page = anyfiles_pdf.read_pdf_info(data).pages[0]
    assert page.crop_box.x == 10.0
    assert page.crop_box.width == 580.0
    assert page.trim_box.height == 760.0
    assert page.bleed_box == page.crop_box
    assert page.user_unit == 2.0
    assert page.width == 1160.0
    assert page.defined_boxes == frozenset({"media", "crop", "trim"})


def test_result_classes_compare_by_value() -> None:
    a = anyfiles_pdf.read_pdf_info(DOC)
    b = anyfiles_pdf.read_pdf_info(bytearray(DOC))
    assert a is not b
    assert a == b
    assert hash(a) == hash(b)
    assert a.pages[0] == b.pages[1]
    assert hash(a.pages[0]) == hash(b.pages[1])
    assert a.pages[0].media_box == b.pages[0].media_box
    assert hash(a.pages[0].media_box) == hash(b.pages[0].media_box)
    assert len({a, b}) == 1
    other = anyfiles_pdf.read_pdf_info(LANDSCAPE)
    assert a != other
    assert a.pages[0] != other.pages[1]
    assert a.pages[0].media_box != other.pages[1].media_box
    assert a != "PdfInfo"  # type: ignore[comparison-overlap]
    assert a.pages[0] != 1  # type: ignore[comparison-overlap]


def test_result_classes_are_frozen_and_not_iterable() -> None:
    info = anyfiles_pdf.read_pdf_info(DOC)
    page = info.pages[0]
    rect = page.media_box
    for value in (info, page, rect):
        with pytest.raises(TypeError):
            iter(value)  # type: ignore[call-overload]
    with pytest.raises(AttributeError):
        info.version = "2.0"  # type: ignore[misc]
    with pytest.raises(AttributeError):
        rect.x = 1.0  # type: ignore[misc]
    # Each access returns a new list of the same objects.
    assert info.pages is not info.pages
    assert info.pages[0] is info.pages[0]
    with pytest.raises(TypeError):
        PdfRect()


def test_result_class_reprs() -> None:
    info = anyfiles_pdf.read_pdf_info(DOC)
    assert repr(info) == "PdfInfo(version='1.7', page_count=3, encrypted=False, repaired=False)"
    assert repr(info.pages[0]) == "PdfPageInfo(width=612.0, height=792.0, rotation=0)"
    assert repr(info.pages[0].media_box) == "PdfRect(x=0.0, y=0.0, width=612.0, height=792.0)"


def test_read_pdf_info_reports_repairs() -> None:
    # A wrong startxref makes the parser reconstruct the table.
    data = re.sub(rb"startxref\n\d+", b"startxref\n9", DOC)
    info = anyfiles_pdf.read_pdf_info(data)
    assert info.repaired
    assert info.page_count == 3


def test_parse_error() -> None:
    with pytest.raises(PdfParseError) as error:
        anyfiles_pdf.read_pdf_info(b"not a pdf")
    assert isinstance(error.value, PdfError)
    assert isinstance(error.value, ValueError)
    assert error.value.input is None


# ---------------------------------------------------------------------------
# Encryption
# ---------------------------------------------------------------------------


def test_encrypted_file_needs_the_password() -> None:
    data = encrypted_pdf()
    with pytest.raises(PdfPasswordError) as error:
        anyfiles_pdf.read_pdf_info(data)
    assert isinstance(error.value, PdfError)
    assert error.value.input is None
    with pytest.raises(PdfPasswordError):
        anyfiles_pdf.read_pdf_info(data, password="wrong")
    info = anyfiles_pdf.read_pdf_info(data, password="user")
    assert info.encrypted
    assert info.page_count == 2
    assert anyfiles_pdf.read_pdf_info(data, password=b"owner").page_count == 2


def test_file_with_only_an_owner_password_opens() -> None:
    info = anyfiles_pdf.read_pdf_info(encrypted_pdf(user=b""))
    assert info.encrypted
    assert info.page_count == 2


def test_password_of_an_unencrypted_file_is_ignored() -> None:
    assert anyfiles_pdf.read_pdf_info(DOC, password="anything").page_count == 3


def test_password_types() -> None:
    with pytest.raises(TypeError):
        anyfiles_pdf.read_pdf_info(DOC, password=1)  # type: ignore[arg-type]


def test_remove_the_password() -> None:
    data = encrypted_pdf()
    out = anyfiles_pdf.select_pages(data, slice(None), password="user")
    info = anyfiles_pdf.read_pdf_info(out)
    assert not info.encrypted
    assert info.page_count == 2


def test_unsupported_security_handler() -> None:
    data = build_pdf(
        {
            1: b"<< /Type /Catalog /Pages 2 0 R >>",
            2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            4: b"<< /Filter /Custom /V 1 /R 2 >>",
        },
        trailer="/Root 1 0 R /Encrypt 4 0 R /ID [<00> <00>]",
    )
    with pytest.raises(UnsupportedPdfError) as error:
        anyfiles_pdf.read_pdf_info(data)
    assert isinstance(error.value, PdfError)


# ---------------------------------------------------------------------------
# Sources
# ---------------------------------------------------------------------------


def test_buffer_sources() -> None:
    for data in (DOC, bytearray(DOC), memoryview(DOC), memoryview(bytearray(DOC))):
        assert page_count(anyfiles_pdf.select_pages(data, 0)) == 1


def test_non_contiguous_buffer() -> None:
    doubled = bytes(b for byte in DOC for b in (byte, 0))
    view = memoryview(doubled)[::2]
    assert view.tobytes() == DOC
    assert page_count(anyfiles_pdf.select_pages(view, 0)) == 1


def test_mmap_source(tmp_path: Path) -> None:
    path = tmp_path / "in.pdf"
    path.write_bytes(DOC)
    with path.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as mapped:
        assert anyfiles_pdf.read_pdf_info(mapped).page_count == 3
        assert page_count(anyfiles_pdf.merge_pdfs([mapped, PdfPart(mapped, pages=0)])) == 4


def test_path_sources(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    path = tmp_path / "in.pdf"
    path.write_bytes(DOC)
    assert anyfiles_pdf.read_pdf_info(path).page_count == 3
    assert anyfiles_pdf.read_pdf_info(str(path)).page_count == 3
    monkeypatch.chdir(tmp_path)
    assert anyfiles_pdf.read_pdf_info("in.pdf").page_count == 3


def test_output_can_replace_an_input_file(tmp_path: Path) -> None:
    path = tmp_path / "in.pdf"
    path.write_bytes(DOC)
    path.write_bytes(anyfiles_pdf.remove_pages(path, 0))
    assert anyfiles_pdf.read_pdf_info(path).page_count == 2


@pytest.mark.skipif(sys.platform != "linux", reason="needs a file system that allows non-UTF-8 names")
def test_path_with_surrogate_escapes(tmp_path: Path) -> None:
    name = os.fsdecode(b"caf\xe9.pdf")
    (tmp_path / name).write_bytes(DOC)
    assert anyfiles_pdf.read_pdf_info(str(tmp_path / name)).page_count == 3
    assert anyfiles_pdf.read_pdf_info(tmp_path / name).page_count == 3


def test_bytes_are_a_buffer_not_a_path(tmp_path: Path) -> None:
    path = tmp_path / "in.pdf"
    path.write_bytes(DOC)
    with pytest.raises(PdfParseError):
        anyfiles_pdf.read_pdf_info(os.fsencode(path))
    assert anyfiles_pdf.read_pdf_info(os.fsdecode(os.fsencode(path))).page_count == 3


def test_missing_file(tmp_path: Path) -> None:
    path = tmp_path / "missing.pdf"
    with pytest.raises(FileNotFoundError) as error:
        anyfiles_pdf.read_pdf_info(path)
    assert error.value.filename == path
    assert not hasattr(error.value, "input")
    with pytest.raises(FileNotFoundError) as error:
        anyfiles_pdf.select_pages(str(path), 0)
    assert error.value.filename == str(path)


@pytest.mark.skipif(sys.platform != "linux", reason="the error of reading a directory differs")
def test_directory_path(tmp_path: Path) -> None:
    with pytest.raises(IsADirectoryError):
        anyfiles_pdf.read_pdf_info(tmp_path)


@pytest.mark.parametrize(
    ("text", "hint"),
    [
        ("%PDF-1.7\n...", "content of a PDF file"),
        ("JVBERi0xLjcK", "base64.b64decode(text)"),
        ("data:application/pdf;base64,JVBERi0x", 'base64.b64decode(text.partition(",")[2])'),
        ("http://example.com/a.pdf", "urllib.request.urlopen(url).read()"),
        ("https://example.com/a.pdf", "urllib.request.urlopen(url).read()"),
        ("HTTPS://example.com/a.pdf", "urllib.request.urlopen(url).read()"),
        ("Data:application/pdf;base64,JVBERi0x", 'base64.b64decode(text.partition(",")[2])'),
    ],
)
def test_strings_that_are_not_paths(text: str, hint: str) -> None:
    with pytest.raises(ValueError) as error:
        anyfiles_pdf.read_pdf_info(text)
    assert not isinstance(error.value, PdfError)
    assert hint in str(error.value)
    assert "pathlib.Path" in str(error.value)
    with pytest.raises(ValueError):
        PdfPart(text)
    # In merge_pdfs, the error is a PdfError with the index of the input.
    with pytest.raises(PdfError) as merge_error:
        anyfiles_pdf.merge_pdfs([DOC, text])
    assert merge_error.value.input == 1
    assert hint in str(merge_error.value)


def test_path_object_and_dot_slash_pass_a_prefixed_path(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    Path("%PDF.pdf").write_bytes(DOC)
    assert anyfiles_pdf.read_pdf_info(Path("%PDF.pdf")).page_count == 3
    assert anyfiles_pdf.read_pdf_info("./%PDF.pdf").page_count == 3


def test_file_objects_are_rejected() -> None:
    with pytest.raises(TypeError, match=r"pass f\.read\(\), or bio\.getbuffer\(\) for io\.BytesIO"):
        anyfiles_pdf.read_pdf_info(io.BytesIO(DOC))  # type: ignore[arg-type]
    assert anyfiles_pdf.read_pdf_info(io.BytesIO(DOC).getbuffer()).page_count == 3
    with pytest.raises(TypeError) as error:
        anyfiles_pdf.merge_pdfs([DOC, io.BytesIO(DOC)])  # type: ignore[list-item]
    assert getattr(error.value, "input", None) == 1


def test_other_types_are_rejected() -> None:
    for value in (1, 1.5, None, [DOC]):
        with pytest.raises(TypeError):
            anyfiles_pdf.read_pdf_info(value)  # type: ignore[arg-type]


# ---------------------------------------------------------------------------
# Page selections
# ---------------------------------------------------------------------------


def test_select_page_ranges() -> None:
    out = anyfiles_pdf.select_page_ranges(DOC, "z,1,1,1-r2")
    assert page_tags(out) == ["doc-page-2", "doc-page-0", "doc-page-0", "doc-page-0", "doc-page-1"]
    with pytest.raises(ValueError):
        anyfiles_pdf.select_page_ranges(DOC, "0")
    with pytest.raises(PageIndexError):
        anyfiles_pdf.select_page_ranges(DOC, "4")


def test_select_pages_order_and_repeats() -> None:
    out = anyfiles_pdf.select_pages(DOC, [2, 0, 0, slice(None, None, -1)])
    assert page_tags(out) == ["doc-page-2", "doc-page-0", "doc-page-0", "doc-page-2", "doc-page-1", "doc-page-0"]


def test_selection_forms() -> None:
    assert page_tags(anyfiles_pdf.select_pages(DOC, -1)) == ["doc-page-2"]
    assert page_tags(anyfiles_pdf.select_pages(DOC, slice(1, None))) == ["doc-page-1", "doc-page-2"]
    assert page_tags(anyfiles_pdf.select_pages(DOC, range(2))) == ["doc-page-0", "doc-page-1"]
    assert page_tags(anyfiles_pdf.select_pages(DOC, Index(1))) == ["doc-page-1"]
    assert page_tags(anyfiles_pdf.select_pages(DOC, [Index(2), Index(0)])) == ["doc-page-2", "doc-page-0"]
    assert page_tags(anyfiles_pdf.select_pages(DOC, slice(Index(0), Index(3), Index(2)))) == [
        "doc-page-0",
        "doc-page-2",
    ]
    # Values outside the document are clamped, also very large ones.
    assert page_tags(anyfiles_pdf.select_pages(DOC, slice(-(10**30), 10**30))) == [
        "doc-page-0",
        "doc-page-1",
        "doc-page-2",
    ]


def test_generators_are_read_once() -> None:
    reads = []

    def pages() -> Iterator[int]:
        for page in (2, 1):
            reads.append(page)
            yield page

    assert page_tags(anyfiles_pdf.select_pages(DOC, pages())) == ["doc-page-2", "doc-page-1"]
    assert reads == [2, 1]
    generator = pages()
    part = PdfPart(DOC, pages=generator)
    assert part.pages == [2, 1]
    assert list(generator) == []
    assert part.pages == [2, 1]


def test_tuples_are_rejected() -> None:
    with pytest.raises(TypeError, match="slice"):
        anyfiles_pdf.select_pages(DOC, (0, 2))
    with pytest.raises(TypeError, match="slice"):
        anyfiles_pdf.select_pages(DOC, [(0, 2)])  # type: ignore[list-item]
    with pytest.raises(TypeError):
        anyfiles_pdf.remove_pages(DOC, (0,))
    with pytest.raises(TypeError):
        anyfiles_pdf.rotate_pages(DOC, 90, pages=(0, 1))
    with pytest.raises(TypeError):
        PdfPart(DOC, pages=(0, 1))
    with pytest.raises(TypeError, match="tuple"):
        anyfiles_pdf.split_pdf(DOC, ranges=(0, 3))
    with pytest.raises(TypeError):
        anyfiles_pdf.split_pdf(DOC, ranges=[(0, 3)])


def test_other_selection_types_are_rejected() -> None:
    for pages in ("1-2", b"\x00", 1.0, [1.0], ["1"], None, [[0]], object(), slice(0.5, 2)):
        with pytest.raises(TypeError):
            anyfiles_pdf.select_pages(DOC, pages)  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="parse_page_ranges"):
        anyfiles_pdf.select_pages(DOC, "1-2")  # type: ignore[arg-type]


def test_page_index_errors() -> None:
    with pytest.raises(PageIndexError) as error:
        anyfiles_pdf.select_pages(DOC, -20)
    assert error.value.page == -20
    assert error.value.page_count == 3
    assert error.value.input is None
    assert isinstance(error.value, IndexError)
    assert isinstance(error.value, PdfError)
    assert isinstance(error.value, ValueError)
    with pytest.raises(IndexError):
        anyfiles_pdf.remove_pages(DOC, 3)


class Index:
    def __init__(self, value: int) -> None:
        self.value = value

    def __index__(self) -> int:
        return self.value


def test_page_index_errors_keep_indices_outside_int64() -> None:
    one = make_pdf(((612, 792),))
    huge = 1 << 100
    for value in (huge, -huge, (1 << 63), -(1 << 63) - 1, (1 << 63) - 1, -(1 << 63)):
        for pages in (value, [value], Index(value), [Index(value)]):
            with pytest.raises(PageIndexError) as error:
                anyfiles_pdf.select_pages(one, pages)  # type: ignore[arg-type]
            assert error.value.page == value
            assert error.value.page_count == 1
        with pytest.raises(PageIndexError) as error:
            anyfiles_pdf.remove_pages(one, [value])
        assert error.value.page == value
        with pytest.raises(PageIndexError) as error:
            anyfiles_pdf.split_pdf(one, ranges=[[0], [value]])
        assert error.value.page == value
        with pytest.raises(PageIndexError) as error:
            anyfiles_pdf.rotate_pages(one, 90, pages=[value])
        assert error.value.page == value
        with pytest.raises(PageIndexError) as error:
            anyfiles_pdf.rotate_pages(one, {value: 90})
        assert error.value.page == value
        with pytest.raises(PageIndexError) as error:
            anyfiles_pdf.merge_pdfs([one, PdfPart(one, pages=[0, value])])
        assert error.value.page == value
    # The first index that fails is the one that the error reports.
    with pytest.raises(PageIndexError) as error:
        anyfiles_pdf.select_pages(one, [0, 1 << 101, 1 << 100])
    assert error.value.page == 1 << 101
    with pytest.raises(PageIndexError) as error:
        anyfiles_pdf.select_pages(one, [5, 1 << 100])
    assert error.value.page == 5
    # Valid selections and slices with out-of-range bounds still work.
    assert anyfiles_pdf.read_pdf_info(anyfiles_pdf.select_pages(one, [0])).pages
    anyfiles_pdf.select_pages(one, slice(0, 1 << 100))
    anyfiles_pdf.select_pages(one, slice(-(1 << 100), 1))


def test_selections_that_select_no_pages() -> None:
    with pytest.raises(PdfError):
        anyfiles_pdf.select_pages(DOC, [])
    with pytest.raises(PdfError):
        anyfiles_pdf.select_pages(DOC, slice(2, 0))
    assert page_count(anyfiles_pdf.remove_pages(DOC, [])) == 3
    with pytest.raises(PdfError):
        anyfiles_pdf.remove_pages(DOC, slice(None))
    with pytest.raises(PdfError):
        anyfiles_pdf.select_pages(DOC, slice(None, None, 0))


def test_remove_pages_removes_a_set() -> None:
    out = anyfiles_pdf.remove_pages(DOC, [0, 0, -3])
    assert page_tags(out) == ["doc-page-1", "doc-page-2"]


# ---------------------------------------------------------------------------
# parse_page_ranges
# ---------------------------------------------------------------------------


def test_parse_page_ranges_without_page_count() -> None:
    parse = anyfiles_pdf.parse_page_ranges
    assert parse("1-3, 5, 8-") == [slice(0, 3), 4, slice(7, None)]
    assert parse("3") == [2]
    assert parse("z") == [-1]
    assert parse("N") == [-1]
    assert parse("r2") == [-2]
    assert parse("2 to 5") == [slice(1, 5)]
    assert parse("5-2") == [slice(4, 0, -1)]
    assert parse("3-1") == [slice(2, None, -1)]
    assert parse("all") == [slice(None)]
    assert parse("1-z:odd") == [slice(None, None, 2)]
    assert parse("1-10,x3-4") == [slice(0, 2), slice(4, 10)]
    assert parse("r1-z:even") == []


def test_parse_page_ranges_bounds_repeated_groups() -> None:
    parse = anyfiles_pdf.parse_page_ranges
    assert parse("all,all", page_count=3) == [0, 1, 2, 0, 1, 2]
    with pytest.raises(ValueError):
        parse(",".join(["all"] * 5000), page_count=2**20)
    with pytest.raises(ValueError):
        parse(",".join(["all"] * 5), page_count=2**20)
    # A small selection still works in the same process.
    assert parse("2,all", page_count=3) == [1, 0, 1, 2]
    with pytest.raises(PageIndexError):
        parse("all,all,13", page_count=12)


def test_select_pages_bounds_a_repeated_selection() -> None:
    assert page_count(anyfiles_pdf.select_pages(DOC, [slice(None)] * 3)) == 9
    with pytest.raises(ValueError):
        anyfiles_pdf.select_pages(DOC, [slice(None)] * 1_500_000)


def test_parse_page_ranges_with_page_count() -> None:
    parse = anyfiles_pdf.parse_page_ranges
    assert parse("4-10,x7-9,12-8,xr5", page_count=15) == [3, 4, 5, 9, 11, 9, 8, 7]
    assert parse("5,7-9,12:odd", page_count=15) == [4, 7, 11]
    assert parse("1-z", page_count=Index(2)) == [0, 1]
    with pytest.raises(PageIndexError) as error:
        parse("r20", page_count=15)
    assert error.value.page == -20
    assert error.value.page_count == 15
    with pytest.raises(PageIndexError) as error:
        parse("13", page_count=12)
    assert error.value.page == 12


def test_parse_page_ranges_errors() -> None:
    parse = anyfiles_pdf.parse_page_ranges
    for text in ("", "1,,3", "1,3,", "0", "r0", "x1", "1:odd,2"):
        with pytest.raises(ValueError):
            parse(text)
    with pytest.raises(ValueError, match="page"):
        parse("3-r2")
    assert parse("3-r2", page_count=5) == [2, 3]
    with pytest.raises(ValueError):
        parse("1", page_count=-1)
    with pytest.raises(ValueError):
        parse("1", page_count=2**20 + 1)
    with pytest.raises(ValueError):
        parse("1", page_count=10**30)
    with pytest.raises(TypeError):
        parse("1", page_count=1.0)  # type: ignore[call-overload]
    with pytest.raises(TypeError):
        parse(1)  # type: ignore[call-overload]


def test_parse_page_ranges_result_is_a_selection() -> None:
    assert page_tags(anyfiles_pdf.select_pages(DOC, anyfiles_pdf.parse_page_ranges("3-1"))) == [
        "doc-page-2",
        "doc-page-1",
        "doc-page-0",
    ]


# ---------------------------------------------------------------------------
# Rotation
# ---------------------------------------------------------------------------


def rotations(data: bytes) -> List[int]:
    return [page.rotation for page in anyfiles_pdf.read_pdf_info(data).pages]


def test_rotate_pages_uniform() -> None:
    assert rotations(anyfiles_pdf.rotate_pages(DOC, 90)) == [90, 90, 90]
    assert rotations(anyfiles_pdf.rotate_pages(DOC, -90, pages=[0, 0])) == [270, 0, 0]
    assert rotations(anyfiles_pdf.rotate_pages(DOC, Index(450), pages=slice(1, None))) == [0, 90, 90]
    rotated = make_pdf(rotations=(90, 180, 270))
    assert rotations(anyfiles_pdf.rotate_pages(rotated, 90)) == [180, 270, 0]
    assert rotations(anyfiles_pdf.rotate_pages(rotated, 90, mode="set")) == [90, 90, 90]
    assert rotations(anyfiles_pdf.rotate_pages(rotated, 90, mode=None)) == [180, 270, 0]


def test_rotate_pages_mapping_and_sequence() -> None:
    assert rotations(anyfiles_pdf.rotate_pages(DOC, {0: 90, -1: -90})) == [90, 0, 270]
    assert rotations(anyfiles_pdf.rotate_pages(DOC, {Index(1): Index(180)})) == [0, 180, 0]  # type: ignore[dict-item]
    assert rotations(anyfiles_pdf.rotate_pages(DOC, [90, None, 180])) == [90, 0, 180]
    assert rotations(anyfiles_pdf.rotate_pages(DOC, (None, 90))) == [0, 90, 0]
    # Items past the end are allowed only when they are None.
    assert rotations(anyfiles_pdf.rotate_pages(DOC, [90, None, None, None, None])) == [90, 0, 0]
    with pytest.raises(PageIndexError) as error:
        anyfiles_pdf.rotate_pages(DOC, [None, None, None, None, 90])
    assert error.value.page == 4


def test_rotate_pages_errors() -> None:
    with pytest.raises(ValueError):
        anyfiles_pdf.rotate_pages(DOC, 45)
    with pytest.raises(ValueError):
        anyfiles_pdf.rotate_pages(DOC, {0: 45})
    with pytest.raises(ValueError):
        anyfiles_pdf.rotate_pages(DOC, [None, 100])
    with pytest.raises(ValueError):
        anyfiles_pdf.rotate_pages(DOC, 90 * 10**30)
    with pytest.raises(TypeError):
        anyfiles_pdf.rotate_pages(DOC, 90.0)  # type: ignore[call-overload]
    with pytest.raises(TypeError):
        anyfiles_pdf.rotate_pages(DOC, [90.0])  # type: ignore[list-item]
    with pytest.raises(TypeError):
        anyfiles_pdf.rotate_pages(DOC, {"0": 90})  # type: ignore[dict-item]
    with pytest.raises(TypeError):
        anyfiles_pdf.rotate_pages(DOC, "90")  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="pages"):
        anyfiles_pdf.rotate_pages(DOC, {0: 90}, pages=[0])  # type: ignore[call-overload]
    with pytest.raises(ValueError, match="pages"):
        anyfiles_pdf.rotate_pages(DOC, [90], pages=[0])  # type: ignore[call-overload]
    # Two keys for the same page.
    with pytest.raises(PdfError):
        anyfiles_pdf.rotate_pages(DOC, {0: 90, -3: 90})
    with pytest.raises(PageIndexError):
        anyfiles_pdf.rotate_pages(DOC, {3: 90})
    with pytest.raises(ValueError, match="'add' or 'set'"):
        anyfiles_pdf.rotate_pages(DOC, 90, mode="relative")  # type: ignore[call-overload]
    with pytest.raises(TypeError):
        anyfiles_pdf.rotate_pages(DOC, 90, mode=1)  # type: ignore[call-overload]


# ---------------------------------------------------------------------------
# split_pdf
# ---------------------------------------------------------------------------


def test_split_pdf() -> None:
    files = anyfiles_pdf.split_pdf(DOC)
    assert isinstance(files, list)
    assert [page_tags(f) for f in files] == [["doc-page-0"], ["doc-page-1"], ["doc-page-2"]]
    files = anyfiles_pdf.split_pdf(DOC, every=2)
    assert [page_count(f) for f in files] == [2, 1]
    files = anyfiles_pdf.split_pdf(DOC, every=Index(5))
    assert [page_count(f) for f in files] == [3]
    files = anyfiles_pdf.split_pdf(DOC, ranges=[slice(0, 2), [2, 0], -1])
    assert [page_tags(f) for f in files] == [
        ["doc-page-0", "doc-page-1"],
        ["doc-page-2", "doc-page-0"],
        ["doc-page-2"],
    ]
    files = anyfiles_pdf.split_pdf(DOC, ranges=(s for s in [slice(1, 2)]))
    assert [page_tags(f) for f in files] == [["doc-page-1"]]
    assert len(anyfiles_pdf.split_pdf(DOC, document_data=True)) == 3


def test_split_pdf_errors() -> None:
    with pytest.raises(ValueError):
        anyfiles_pdf.split_pdf(DOC, ranges=[[0]], every=1)
    with pytest.raises(PdfError):
        anyfiles_pdf.split_pdf(DOC, every=0)
    with pytest.raises(ValueError):
        anyfiles_pdf.split_pdf(DOC, every=-1)
    with pytest.raises(PdfError):
        anyfiles_pdf.split_pdf(DOC, ranges=[])
    with pytest.raises(PdfError):
        anyfiles_pdf.split_pdf(DOC, ranges=[[0], []])
    with pytest.raises(PageIndexError):
        anyfiles_pdf.split_pdf(DOC, ranges=[[5]])
    for ranges in ("1-2", 0, slice(0, 2), b"\x00"):
        with pytest.raises(TypeError):
            anyfiles_pdf.split_pdf(DOC, ranges=ranges)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles_pdf.split_pdf(DOC, every=1.0)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles_pdf.split_pdf(DOC, document_data=1)  # type: ignore[arg-type]


# ---------------------------------------------------------------------------
# merge_pdfs and PdfPart
# ---------------------------------------------------------------------------


def test_merge_pdfs() -> None:
    other = make_pdf(((100, 100),), tag="other")
    out = anyfiles_pdf.merge_pdfs([DOC, other])
    assert page_tags(out) == ["doc-page-0", "doc-page-1", "doc-page-2", "other-page-0"]
    out = anyfiles_pdf.merge_pdfs(iter([PdfPart(other), PdfPart(DOC, pages=[2, 0])]))
    assert page_tags(out) == ["other-page-0", "doc-page-2", "doc-page-0"]


def test_merge_pdfs_rotates_parts() -> None:
    out = anyfiles_pdf.merge_pdfs([PdfPart(DOC, pages=0, rotate=90), PdfPart(DOC, pages=1, rotate=180, rotate_mode="set")])
    assert rotations(out) == [90, 180]


def test_merge_pdfs_rejects_one_source(tmp_path: Path) -> None:
    path = tmp_path / "in.pdf"
    path.write_bytes(DOC)
    for inputs in (str(path), path, DOC, bytearray(DOC), memoryview(DOC), PdfPart(DOC), 1):
        with pytest.raises(TypeError, match="iterable"):
            anyfiles_pdf.merge_pdfs(inputs)  # type: ignore[arg-type]


def test_merge_pdfs_errors_have_the_input() -> None:
    with pytest.raises(PdfError):
        anyfiles_pdf.merge_pdfs([])
    with pytest.raises(PageIndexError) as page_error:
        anyfiles_pdf.merge_pdfs([DOC, PdfPart(DOC, pages=0), PdfPart(make_pdf(tag="b"), pages=5)])
    assert page_error.value.input == 2
    assert page_error.value.page == 5
    with pytest.raises(PdfParseError) as parse_error:
        anyfiles_pdf.merge_pdfs([DOC, b"garbage"])
    assert parse_error.value.input == 1
    encrypted = encrypted_pdf()
    with pytest.raises(PdfPasswordError) as password_error:
        anyfiles_pdf.merge_pdfs([DOC, encrypted])
    assert password_error.value.input == 1
    with pytest.raises(PdfError) as conflict:
        anyfiles_pdf.merge_pdfs([PdfPart(encrypted, password="user"), PdfPart(encrypted, password="other")])
    assert conflict.value.input == 1
    with pytest.raises(TypeError) as type_error:
        anyfiles_pdf.merge_pdfs([DOC, DOC, 3])  # type: ignore[list-item]
    assert getattr(type_error.value, "input", None) == 2


def test_merge_pdfs_file_errors_have_the_input(tmp_path: Path) -> None:
    path = tmp_path / "in.pdf"
    path.write_bytes(DOC)
    missing = tmp_path / "missing.pdf"
    with pytest.raises(FileNotFoundError) as error:
        anyfiles_pdf.merge_pdfs([path, DOC, missing, PdfPart(missing, pages=0)])
    assert error.value.filename == missing
    assert getattr(error.value, "input", None) == 2


@pytest.mark.skipif(sys.platform == "win32", reason="Windows writes the zeros of a sparse file")
def test_a_path_over_the_read_budget_fails(tmp_path: Path) -> None:
    # The file is sparse and 1 GiB + 1 byte long: it fails before it is read.
    huge = tmp_path / "huge.pdf"
    with open(huge, "wb") as file:
        file.truncate(2**30 + 1)
    with pytest.raises(OSError) as error:
        anyfiles_pdf.select_pages(huge, 0)
    assert error.value.errno == errno.EFBIG
    assert error.value.filename == huge
    with pytest.raises(OSError) as error:
        anyfiles_pdf.read_pdf_info(str(huge))
    assert error.value.errno == errno.EFBIG
    path = tmp_path / "in.pdf"
    path.write_bytes(DOC)
    with pytest.raises(OSError) as error:
        anyfiles_pdf.merge_pdfs([path, DOC, huge])
    assert error.value.errno == errno.EFBIG
    assert error.value.filename == huge
    assert getattr(error.value, "input", None) == 2
    # Regular inputs keep their results.
    assert page_count(anyfiles_pdf.merge_pdfs([path, DOC])) == 6


def test_password_of_a_source_is_given_once() -> None:
    encrypted = encrypted_pdf()
    out = anyfiles_pdf.merge_pdfs([PdfPart(encrypted, pages=0), PdfPart(encrypted, pages=1, password="user")])
    assert page_count(out) == 2


def test_merge_pdfs_base() -> None:
    cover = make_pdf(((100, 100),), tag="cover")
    out = anyfiles_pdf.merge_pdfs([cover, DOC], base=1)
    assert page_tags(out) == ["cover-page-0", "doc-page-0", "doc-page-1", "doc-page-2"]
    assert anyfiles_pdf.merge_pdfs([cover, DOC], base=-1) == out
    assert anyfiles_pdf.merge_pdfs([cover, DOC], base=Index(1)) == out
    with pytest.raises(PdfError):
        anyfiles_pdf.merge_pdfs([cover, DOC], base=2)
    with pytest.raises(PdfError):
        anyfiles_pdf.merge_pdfs([cover, DOC], base=10**30)
    with pytest.raises(TypeError):
        anyfiles_pdf.merge_pdfs([cover, DOC], base="0")  # type: ignore[arg-type]


def count_streams(data: bytes, tag: str) -> int:
    """Counts the copies of the content streams whose marker starts with
    `tag` in an output written without object streams."""
    return len(re.findall(re.escape(tag.encode()) + rb"-page-\d+", data))


def test_source_identity_by_object() -> None:
    data = make_pdf(((612, 792),), tag="ident")
    # The same object: one source, so the page copies share the stream.
    out = anyfiles_pdf.merge_pdfs([data, PdfPart(data), data], object_streams=False)
    assert page_count(out) == 3
    assert count_streams(out, "ident") == 1
    # Equal bytes in different objects: different sources.
    copy = bytes(bytearray(data))
    assert copy is not data
    out = anyfiles_pdf.merge_pdfs([data, copy], object_streams=False)
    assert count_streams(out, "ident") == 2
    # One bytearray object, used twice, is one source too.
    array = bytearray(data)
    out = anyfiles_pdf.merge_pdfs([array, PdfPart(array)], object_streams=False)
    assert count_streams(out, "ident") == 1


def test_source_identity_by_absolute_path(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    Path("in.pdf").write_bytes(make_pdf(((612, 792),), tag="path"))
    Path("dir").mkdir()
    out = anyfiles_pdf.merge_pdfs(
        ["in.pdf", "./in.pdf", Path("in.pdf"), tmp_path / "in.pdf", "dir/../in.pdf"],
        object_streams=False,
    )
    assert page_count(out) == 5
    assert count_streams(out, "path") == 1


@pytest.mark.skipif(sys.platform == "win32", reason="needs symbolic links")
def test_source_identity_follows_symbolic_links(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    (tmp_path / "destination" / "nested").mkdir(parents=True)
    (tmp_path / "link").symlink_to(tmp_path / "destination" / "nested", target_is_directory=True)
    (tmp_path / "destination" / "input.pdf").write_bytes(make_pdf(((100, 200),)))
    (tmp_path / "input.pdf").write_bytes(make_pdf(((300, 400),)))
    # `link/../input.pdf` is `destination/input.pdf`, not `input.pdf`.
    out = anyfiles_pdf.merge_pdfs(["link/../input.pdf", "input.pdf"], object_streams=False)
    info = anyfiles_pdf.read_pdf_info(out)
    assert [page.width for page in info.pages] == [100, 300]
    # The same file under two names is still one source.
    out = anyfiles_pdf.merge_pdfs(["input.pdf", "./input.pdf", "destination/../input.pdf"], object_streams=False)
    assert [page.width for page in anyfiles_pdf.read_pdf_info(out).pages] == [300, 300, 300]


def test_separate_parts() -> None:
    data = outlined_pdf()
    shared = anyfiles_pdf.merge_pdfs([data, data], object_streams=False)
    separate = anyfiles_pdf.merge_pdfs(
        [PdfPart(data, separate=True), PdfPart(data, separate=True)],
        object_streams=False,
    )
    assert shared.count(b"(Chapter One)") == 1
    assert separate.count(b"(Chapter One)") == 2


def test_outline_options() -> None:
    data = outlined_pdf()
    out = anyfiles_pdf.merge_pdfs([PdfPart(data, outline="Part A")], object_streams=False)
    assert b"(Part A)" in out
    assert b"(Chapter One)" in out
    out = anyfiles_pdf.merge_pdfs([data], outlines=False, object_streams=False)
    assert b"(Chapter One)" not in out
    out = anyfiles_pdf.merge_pdfs([PdfPart(data, outlines=True)], outlines=False, object_streams=False)
    assert b"(Chapter One)" in out
    out = anyfiles_pdf.select_pages(data, [1], outlines=False, object_streams=False)
    assert b"(Chapter" not in out


def test_pdf_part_properties(tmp_path: Path) -> None:
    data = bytearray(DOC)
    part = PdfPart(
        data,
        pages=[Index(0), slice(Index(1), None)],
        rotate=Index(-90),
        rotate_mode="set",
        password="secret",
        outline="Title",
        outlines=False,
        separate=True,
    )
    assert part.data is data
    assert part.pages == [0, slice(1, None)]
    assert part.rotate == -90
    assert part.rotate_mode == "set"
    assert part.password == "secret"
    assert part.outline == "Title"
    assert part.outlines is False
    assert part.separate is True
    assert "secret" not in repr(part)
    default = PdfPart(tmp_path / "in.pdf")
    assert isinstance(default.data, Path)
    assert default.pages is None
    assert default.rotate == 0
    assert default.rotate_mode == "add"
    assert default.password is None
    assert default.outline is None
    assert default.outlines is None
    assert default.separate is False
    none = PdfPart(DOC, pages=None, rotate=None, rotate_mode=None, password=None, outline=None, outlines=None, separate=None)
    assert (none.rotate, none.rotate_mode, none.separate) == (0, "add", False)
    assert PdfPart(DOC, pages=0).pages == [0]
    assert PdfPart(DOC, password=b"pw").password == b"pw"
    assert repr(default).startswith("PdfPart(PosixPath(") or repr(default).startswith("PdfPart(WindowsPath(")


def test_pdf_part_checks_its_arguments() -> None:
    with pytest.raises(PdfError) as error:
        PdfPart(DOC, rotate=45)
    assert error.value.input is None
    with pytest.raises(TypeError):
        PdfPart(DOC, rotate=90.0)  # type: ignore[arg-type]
    with pytest.raises(ValueError):
        PdfPart(DOC, rotate_mode="relative")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        PdfPart(DOC, password=1)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        PdfPart(DOC, outline=1)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        PdfPart(DOC, outlines=1)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        PdfPart(DOC, separate="yes")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        PdfPart(1)  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="f.read"):
        PdfPart(io.BytesIO(DOC))  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        PdfPart(DOC, [0])  # type: ignore[call-arg]
    with pytest.raises(TypeError):

        class Sub(PdfPart):  # type: ignore[misc]
            pass


def test_pdf_part_does_not_hold_the_buffer() -> None:
    data = bytearray(DOC)
    PdfPart(data)
    part = PdfPart(data)
    data.extend(b"\n")
    assert part.data is data


def test_copy_options() -> None:
    out = anyfiles_pdf.select_pages(DOC, 0, object_streams=False, version="1.4")
    assert out.startswith(b"%PDF-1.4")
    assert b"/ObjStm" not in out
    out = anyfiles_pdf.merge_pdfs([DOC], object_streams=True)
    assert b"/ObjStm" in out
    with pytest.raises(PdfError):
        anyfiles_pdf.select_pages(DOC, 0, object_streams=True, version="1.4")
    with pytest.raises(PdfError):
        anyfiles_pdf.select_pages(DOC, 0, version="abc")
    with pytest.raises(TypeError):
        anyfiles_pdf.select_pages(DOC, 0, version=1.4)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles_pdf.select_pages(DOC, 0, object_streams=1)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles_pdf.select_pages(DOC, 0, outlines="no")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles_pdf.merge_pdfs([DOC], page_labels=0)  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="'rename' or 'join'"):
        anyfiles_pdf.merge_pdfs([DOC], form_fields="merge")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles_pdf.merge_pdfs([DOC], form_fields=1)  # type: ignore[arg-type]
    for form_fields in ("rename", "join", None):
        assert page_count(anyfiles_pdf.merge_pdfs([DOC, DOC], form_fields=form_fields)) == 6
    with pytest.raises(TypeError):
        anyfiles_pdf.remove_pages(DOC, 0, outlines=True)  # type: ignore[call-arg]


def test_output_is_deterministic() -> None:
    other = make_pdf(((100, 100),), tag="other")
    assert anyfiles_pdf.merge_pdfs([DOC, other]) == anyfiles_pdf.merge_pdfs([bytearray(DOC), other])
    assert anyfiles_pdf.select_pages(DOC, [2, 1]) == anyfiles_pdf.select_pages(DOC, [2, 1])
    assert anyfiles_pdf.rotate_pages(DOC, 90) == anyfiles_pdf.rotate_pages(DOC, 90)
    assert anyfiles_pdf.split_pdf(DOC) == anyfiles_pdf.split_pdf(DOC)


def test_functions_return_bytes() -> None:
    assert type(anyfiles_pdf.select_pages(DOC, 0)) is bytes
    assert type(anyfiles_pdf.remove_pages(DOC, 0)) is bytes
    assert type(anyfiles_pdf.rotate_pages(DOC, 90)) is bytes
    assert type(anyfiles_pdf.merge_pdfs([DOC])) is bytes
    assert all(type(f) is bytes for f in anyfiles_pdf.split_pdf(DOC))


def test_functions_run_in_threads() -> None:
    results: List[bytes] = []
    lock = threading.Lock()

    def work() -> None:
        out = anyfiles_pdf.merge_pdfs([DOC, LANDSCAPE, DOC])
        with lock:
            results.append(out)

    threads = [threading.Thread(target=work) for _ in range(4)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    assert len(results) == 4
    assert len(set(results)) == 1


def test_page_functions_work_from_many_threads(tmp_path: Path) -> None:
    # On a free-threaded Python, the calls run in parallel. On another
    # Python, the functions release the GIL while they work.
    path = tmp_path / "doc.pdf"
    path.write_bytes(LANDSCAPE)
    encrypted = encrypted_pdf()

    def call() -> Tuple[object, ...]:
        return (
            anyfiles_pdf.merge_pdfs([DOC, PdfPart(path, pages=slice(None, None, -1)), bytearray(DOC)]),
            anyfiles_pdf.select_pages(DOC, [2, 0, 2]),
            anyfiles_pdf.select_pages(encrypted, slice(None), password="user"),
            anyfiles_pdf.remove_pages(path, 1),
            anyfiles_pdf.split_pdf(LANDSCAPE, every=2),
            anyfiles_pdf.rotate_pages(DOC, {0: 90, -1: 180}),
            anyfiles_pdf.read_pdf_info(path),
            anyfiles_pdf.read_pdf_info(encrypted, password="user"),
            anyfiles_pdf.parse_page_ranges("1-z,x2", page_count=3),
        )

    expected = call()
    threads = 8
    barrier = threading.Barrier(threads)

    def call_together(_: int) -> Tuple[object, ...]:
        barrier.wait()
        return call()

    with ThreadPoolExecutor(max_workers=threads) as executor:
        results = list(executor.map(call_together, range(threads)))
    assert results == [expected] * threads


# ---------------------------------------------------------------------------
# Documents with no pages
# ---------------------------------------------------------------------------


def test_zero_page_documents() -> None:
    empty = empty_pdf()
    assert anyfiles_pdf.read_pdf_info(empty).page_count == 0
    assert anyfiles_pdf.read_pdf_info(empty).pages == []
    for pages in (slice(None), [], [slice(None)], range(0), anyfiles_pdf.parse_page_ranges("1-z")):
        assert page_count(anyfiles_pdf.select_pages(empty, pages)) == 0
        assert page_count(anyfiles_pdf.remove_pages(empty, pages)) == 0
        assert page_count(anyfiles_pdf.rotate_pages(empty, 90, pages=pages)) == 0
    assert anyfiles_pdf.split_pdf(empty) == []
    assert page_count(anyfiles_pdf.rotate_pages(empty, 90)) == 0
    assert page_count(anyfiles_pdf.merge_pdfs([empty, empty])) == 0
    assert page_count(anyfiles_pdf.merge_pdfs([empty], base=0)) == 0
    with pytest.raises(PageIndexError) as error:
        anyfiles_pdf.select_pages(empty, 0)
    assert error.value.page_count == 0
    assert anyfiles_pdf.parse_page_ranges("all", page_count=0) == []


# ---------------------------------------------------------------------------
# The examples of the documentation
# ---------------------------------------------------------------------------


def test_example_merge_files(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    Path("a.pdf").write_bytes(make_pdf(tag="a"))
    Path("b.pdf").write_bytes(make_pdf(((100, 100),), tag="b"))

    Path("merged.pdf").write_bytes(anyfiles_pdf.merge_pdfs(["a.pdf", "b.pdf"]))

    assert page_tags(Path("merged.pdf").read_bytes()) == ["a-page-0", "a-page-1", "a-page-2", "b-page-0"]


def test_example_extract_pages() -> None:
    data = make_pdf(((612, 792),) * 5, tag="ex")

    out = anyfiles_pdf.select_pages(data, [slice(0, 3), -1])
    out2 = anyfiles_pdf.select_pages(data, anyfiles_pdf.parse_page_ranges("1-3"))

    assert page_tags(out) == ["ex-page-0", "ex-page-1", "ex-page-2", "ex-page-4"]
    assert page_tags(out2) == ["ex-page-0", "ex-page-1", "ex-page-2"]


def test_example_insert_a_file() -> None:
    doc = make_pdf(((612, 792),) * 4, tag="doc")
    insert = make_pdf(((100, 100),), tag="ins")

    out = anyfiles_pdf.merge_pdfs(
        [PdfPart(doc, pages=slice(0, 2)), insert, PdfPart(doc, pages=slice(2, None))],
        base=0,
    )

    assert page_tags(out) == ["doc-page-0", "doc-page-1", "ins-page-0", "doc-page-2", "doc-page-3"]


def test_example_cover_page() -> None:
    cover = make_pdf(((100, 100),), tag="cover")
    doc = DOC

    out = anyfiles_pdf.merge_pdfs([cover, doc], base=1)

    assert page_tags(out) == ["cover-page-0", "doc-page-0", "doc-page-1", "doc-page-2"]


def test_example_split_into_one_file_per_page(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    Path("in.pdf").write_bytes(DOC)

    for i, f in enumerate(anyfiles_pdf.split_pdf("in.pdf")):
        Path(f"page-{i + 1}.pdf").write_bytes(f)

    assert [page_tags(Path(f"page-{i}.pdf").read_bytes()) for i in (1, 2, 3)] == [
        ["doc-page-0"],
        ["doc-page-1"],
        ["doc-page-2"],
    ]


def test_example_rotate_landscape_pages() -> None:
    data = LANDSCAPE

    info = anyfiles_pdf.read_pdf_info(data)
    landscape = [i for i, p in enumerate(info.pages) if p.width > p.height]
    out = anyfiles_pdf.rotate_pages(data, 90, pages=landscape)

    assert landscape == [1, 3]
    assert rotations(out) == [0, 90, 0, 90]
    assert all(p.width < p.height for p in anyfiles_pdf.read_pdf_info(out).pages)


def test_example_rotate_by_different_angles() -> None:
    data = make_pdf(((612, 792),) * 5)

    out = anyfiles_pdf.rotate_pages(data, {0: 90, 3: 180, -1: -90})

    assert rotations(out) == [90, 0, 0, 180, 270]


def test_example_typed_page_range() -> None:
    data = make_pdf(((612, 792),) * 16, tag="t")

    n = anyfiles_pdf.read_pdf_info(data).page_count
    out = anyfiles_pdf.select_pages(data, anyfiles_pdf.parse_page_ranges("1-10, x3-4, 15-z", page_count=n))
    odd = anyfiles_pdf.select_pages(data, anyfiles_pdf.parse_page_ranges("1-z:odd"))

    assert page_tags(out) == ["t-page-%d" % i for i in (0, 1, 4, 5, 6, 7, 8, 9, 14, 15)]
    assert page_tags(odd) == ["t-page-%d" % i for i in range(0, 16, 2)]


def test_example_remove_the_last_page() -> None:
    data = DOC

    out = anyfiles_pdf.remove_pages(data, -1)

    assert page_tags(out) == ["doc-page-0", "doc-page-1"]


def test_example_collate_duplex_scans() -> None:
    front = make_pdf(tag="front")
    back = make_pdf(tag="back")

    n = anyfiles_pdf.read_pdf_info(front).page_count
    parts: list[PdfPart] = []
    for i in range(n):
        parts += [PdfPart(front, pages=i), PdfPart(back, pages=n - 1 - i)]
    out = anyfiles_pdf.merge_pdfs(parts)

    assert page_tags(out) == [
        "front-page-0",
        "back-page-2",
        "front-page-1",
        "back-page-1",
        "front-page-2",
        "back-page-0",
    ]


def test_example_bookmark_for_each_file(tmp_path: Path) -> None:
    paths = []
    for name in ("intro", "body"):
        path = tmp_path / (name + ".pdf")
        path.write_bytes(make_pdf(((612, 792),), tag=name))
        paths.append(str(path))

    out = anyfiles_pdf.merge_pdfs([PdfPart(p, outline=Path(p).stem) for p in paths])

    rewritten = anyfiles_pdf.select_pages(out, slice(None), object_streams=False)
    assert b"(intro)" in rewritten
    assert b"(body)" in rewritten


def test_example_ask_for_a_password() -> None:
    data = encrypted_pdf(pages=3)

    def ask() -> str:
        return "user"

    password = None
    try:
        anyfiles_pdf.read_pdf_info(data)
    except anyfiles_pdf.PdfPasswordError:
        password = ask()
    out = anyfiles_pdf.remove_pages(data, 0, password=password)

    assert page_count(out) == 2


def test_example_keep_the_data_of_a_moved_document() -> None:
    data = make_pdf(((612, 792),) * 4, tag="data")
    other = make_pdf(((100, 100),), tag="other")

    out = anyfiles_pdf.merge_pdfs([PdfPart(data, pages=[]), other, PdfPart(data, pages=[3, 1])], base=0)

    assert page_tags(out) == ["other-page-0", "data-page-3", "data-page-1"]


def test_example_remove_the_password_of_a_file() -> None:
    data = encrypted_pdf()
    password = "user"

    out = anyfiles_pdf.select_pages(data, slice(None), password=password)

    assert not anyfiles_pdf.read_pdf_info(out).encrypted


# ---------------------------------------------------------------------------
# The public API
# ---------------------------------------------------------------------------


def test_public_names() -> None:
    for name in anyfiles_pdf.__all__:
        assert hasattr(anyfiles_pdf, name), name
    for name in ("PdfSource", "PageSelection", "PageSelectionItem", "PdfPassword"):
        assert name in anyfiles_pdf.__all__
    for cls in (PdfError, PdfParseError, PdfPasswordError, UnsupportedPdfError, PageIndexError, PdfPart, PdfRect, PdfPageInfo, PdfInfo):
        assert cls.__module__ == "anyfiles_pdf"
    assert issubclass(PageIndexError, PdfError)
    assert issubclass(PageIndexError, IndexError)
    assert issubclass(PdfError, ValueError)
    assert PdfError("x").input is None
    item: PageSelectionItem = 1
    assert isinstance(item, int)
