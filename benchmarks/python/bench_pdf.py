"""anyformat-pdf against pypdf and PyMuPDF.

The results go to apps/docs/docs/guide/python/migrate-from-pypdf.mdx and
apps/docs/docs/guide/python/migrate-from-pymupdf.mdx.

The pypdf and PyMuPDF cases use the code of the guides. The single-file cases
pass the files as bytes. The thread pool case passes paths.
"""

from __future__ import annotations

import io
import os
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

import pymupdf
from pypdf import PdfReader, PdfWriter

import anyformat_pdf
from measure import input_path, measure, report, versions

# A book with 501 pages and an outline, and a paper with 14 pages.
BOOK_PATH = input_path("pdf", "progit.pdf")
PAPER_PATH = input_path("pdf", "tracemonkey.pdf")
BOOK = BOOK_PATH.read_bytes()
PAPER = PAPER_PATH.read_bytes()
BOOK_PAGES = 501
PAPER_PAGES = 14
SELECTED = 10
THREADS = os.cpu_count() or 1
COPIES = 96

Info = list[tuple[float, float, int]]


def pypdf_info(data: bytes) -> Info:
    reader = PdfReader(io.BytesIO(data))
    return [(float(p.mediabox.width), float(p.mediabox.height), p.rotation) for p in reader.pages]


def pymupdf_info(data: bytes) -> Info:
    with pymupdf.open(stream=data, filetype="pdf") as doc:
        return [(p.mediabox.width, p.mediabox.height, p.rotation) for p in doc]


def anyformat_info(data: bytes) -> Info:
    info = anyformat_pdf.read_pdf_info(data)
    return [(p.media_box.width, p.media_box.height, p.rotation) for p in info.pages]


def pypdf_write(writer: PdfWriter) -> bytes:
    out = io.BytesIO()
    writer.write(out)
    return out.getvalue()


def pypdf_merge(inputs: list[bytes]) -> bytes:
    writer = PdfWriter()
    for data in inputs:
        writer.append(io.BytesIO(data))
    return pypdf_write(writer)


def pymupdf_merge(inputs: list[bytes]) -> bytes:
    with pymupdf.open() as doc:
        for data in inputs:
            with pymupdf.open(stream=data, filetype="pdf") as src:
                doc.insert_pdf(src)
        return doc.tobytes()


def pypdf_select(data: bytes, indices: range) -> bytes:
    reader = PdfReader(io.BytesIO(data))
    writer = PdfWriter()
    for i in indices:
        writer.add_page(reader.pages[i])
    return pypdf_write(writer)


def pymupdf_select(data: bytes, indices: range) -> bytes:
    with pymupdf.open(stream=data, filetype="pdf") as doc:
        doc.select(indices)
        return doc.tobytes()


def pypdf_split(data: bytes) -> list[bytes]:
    reader = PdfReader(io.BytesIO(data))
    files = []
    for page in reader.pages:
        writer = PdfWriter()
        writer.add_page(page)
        files.append(pypdf_write(writer))
    return files


def pymupdf_split(data: bytes) -> list[bytes]:
    files = []
    with pymupdf.open(stream=data, filetype="pdf") as src:
        for i in range(src.page_count):
            with pymupdf.open() as out:
                out.insert_pdf(src, from_page=i, to_page=i)
                files.append(out.tobytes())
    return files


def pypdf_rotate(data: bytes) -> bytes:
    writer = PdfWriter(clone_from=io.BytesIO(data))
    for page in writer.pages:
        page.rotate(90)
    return pypdf_write(writer)


def pymupdf_rotate(data: bytes) -> bytes:
    with pymupdf.open(stream=data, filetype="pdf") as doc:
        for page in doc:
            page.set_rotation((page.rotation + 90) % 360)
        return doc.tobytes()


# The functions of the thread pool case. They remove the first page of a file,
# as the example in "Process files in threads" of the PyMuPDF guide does.
def pypdf_drop_first_page(path: Path) -> bytes:
    writer = PdfWriter(clone_from=path)
    writer.remove_page(0)
    return pypdf_write(writer)


def pymupdf_drop_first_page(path: Path) -> bytes:
    with pymupdf.open(path) as doc:
        doc.delete_page(0)
        return doc.tobytes()


def anyformat_drop_first_page(path: Path) -> bytes:
    return anyformat_pdf.remove_pages(path, 0)


def check(name: str, data: bytes, page_count: int, rotation: int = 0) -> None:
    """Check the page count and the rotation of the first page of a file."""
    info = anyformat_pdf.read_pdf_info(data)
    if info.page_count != page_count or info.pages[0].rotation != rotation:
        raise SystemExit(f"{name}: {info.page_count} pages, rotation {info.pages[0].rotation}")


def rounded(info: Info) -> Info:
    # PyMuPDF gives 32-bit floats.
    return [(round(w, 2), round(h, 2), r) for w, h, r in info]


def check_results() -> None:
    """Check that the packages give the same results before the measurement."""
    expected = rounded(anyformat_info(BOOK))
    for name, fn in [("pypdf", pypdf_info), ("PyMuPDF", pymupdf_info)]:
        if rounded(fn(BOOK)) != expected:
            raise SystemExit(f"{name}: the page sizes differ")

    merged_pages = BOOK_PAGES + PAPER_PAGES
    check("pypdf merge", pypdf_merge([BOOK, PAPER]), merged_pages)
    check("PyMuPDF merge", pymupdf_merge([BOOK, PAPER]), merged_pages)
    check("merge_pdfs", anyformat_pdf.merge_pdfs([BOOK, PAPER]), merged_pages)

    check("pypdf select", pypdf_select(BOOK, range(SELECTED)), SELECTED)
    check("PyMuPDF select", pymupdf_select(BOOK, range(SELECTED)), SELECTED)
    check("select_pages", anyformat_pdf.select_pages(BOOK, slice(0, SELECTED)), SELECTED)

    for name, files in [
        ("pypdf split", pypdf_split(PAPER)),
        ("PyMuPDF split", pymupdf_split(PAPER)),
        ("split_pdf", anyformat_pdf.split_pdf(PAPER)),
    ]:
        if len(files) != PAPER_PAGES:
            raise SystemExit(f"{name}: {len(files)} files")
        for data in files:
            check(name, data, 1)

    check("pypdf rotate", pypdf_rotate(BOOK), BOOK_PAGES, 90)
    check("PyMuPDF rotate", pymupdf_rotate(BOOK), BOOK_PAGES, 90)
    check("rotate_pages", anyformat_pdf.rotate_pages(BOOK, 90), BOOK_PAGES, 90)

    for name, fn in [
        ("pypdf", pypdf_drop_first_page),
        ("PyMuPDF", pymupdf_drop_first_page),
        ("remove_pages", anyformat_drop_first_page),
    ]:
        check(f"{name} remove", fn(PAPER_PATH), PAPER_PAGES - 1)


def main() -> None:
    versions("anyformat-pdf", "pypdf", "pymupdf")
    check_results()

    report(
        f"Read the page count and the page sizes of the book ({BOOK_PAGES} pages)",
        measure(
            {
                "pypdf": lambda: pypdf_info(BOOK),
                "PyMuPDF": lambda: pymupdf_info(BOOK),
                "read_pdf_info": lambda: anyformat_info(BOOK),
            }
        ),
    )
    report(
        f"Merge the book and the paper ({BOOK_PAGES + PAPER_PAGES} pages)",
        measure(
            {
                "pypdf": lambda: pypdf_merge([BOOK, PAPER]),
                "PyMuPDF": lambda: pymupdf_merge([BOOK, PAPER]),
                "merge_pdfs": lambda: anyformat_pdf.merge_pdfs([BOOK, PAPER]),
            }
        ),
    )
    report(
        f"Copy the first {SELECTED} pages of the book to a new file",
        measure(
            {
                "pypdf": lambda: pypdf_select(BOOK, range(SELECTED)),
                "PyMuPDF": lambda: pymupdf_select(BOOK, range(SELECTED)),
                "select_pages": lambda: anyformat_pdf.select_pages(BOOK, slice(0, SELECTED)),
            }
        ),
    )
    report(
        f"Split the paper into {PAPER_PAGES} files",
        measure(
            {
                "pypdf": lambda: pypdf_split(PAPER),
                "PyMuPDF": lambda: pymupdf_split(PAPER),
                "split_pdf": lambda: anyformat_pdf.split_pdf(PAPER),
            }
        ),
    )
    report(
        "Rotate all pages of the book by 90 degrees",
        measure(
            {
                "pypdf": lambda: pypdf_rotate(BOOK),
                "PyMuPDF": lambda: pymupdf_rotate(BOOK),
                "rotate_pages": lambda: anyformat_pdf.rotate_pages(BOOK, 90),
            }
        ),
    )

    # Many files. PyMuPDF does not support threads, so it uses processes, as
    # its documentation recommends. The pools start before the measurement.
    # pypdf takes several seconds for each call, so this group has 3 runs of
    # at least 3 calls.
    paths = [PAPER_PATH] * COPIES
    with ThreadPoolExecutor(THREADS) as threads, ProcessPoolExecutor(THREADS) as processes:
        list(processes.map(pymupdf_drop_first_page, paths))
        report(
            f"Remove the first page of {COPIES} copies of the paper, {THREADS} threads or processes",
            measure(
                {
                    "pypdf, threads": lambda: list(threads.map(pypdf_drop_first_page, paths)),
                    "PyMuPDF, processes": lambda: list(processes.map(pymupdf_drop_first_page, paths)),
                    "remove_pages, threads": lambda: list(threads.map(anyformat_drop_first_page, paths)),
                    "remove_pages, one thread": lambda: [anyformat_drop_first_page(p) for p in paths],
                },
                runs=3,
                min_calls=3,
                warmup=1,
            ),
        )


if __name__ == "__main__":
    main()
