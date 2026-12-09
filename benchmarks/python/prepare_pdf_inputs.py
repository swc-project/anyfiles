"""Generate the two PDF comparison inputs from original text and pixels."""

import random
from pathlib import Path

import pymupdf


def write_pdfs(directory: Path) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    for name, pages, image_size in [("book", 501, 192), ("paper", 14, 256)]:
        rng = random.Random(pages)
        with pymupdf.open() as doc:
            for number in range(1, pages + 1):
                page = doc.new_page(width=612, height=792)
                page.insert_text((72, 72), f"Benchmark {name}, page {number}")
                # Give each page its own image so copying pages also copies resources.
                pixels = rng.randbytes(image_size * image_size)
                image = pymupdf.Pixmap(pymupdf.csGRAY, image_size, image_size, pixels, False)
                page.insert_image(pymupdf.Rect(72, 96, 360, 384), pixmap=image)
            if name == "book":
                doc.set_toc([[1, f"Section {i + 1}", 1 + 4 * i] for i in range(123)])
            path = directory / f"synthetic-{name}.pdf"
            doc.save(path, deflate=True, no_new_id=True)
            print(f"wrote {path.name} ({path.stat().st_size // 1024} KiB)")


if __name__ == "__main__":
    write_pdfs(Path(__file__).resolve().parent.parent / "inputs" / "pdf")
