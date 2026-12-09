"""Download and make the input files of the comparison benchmarks.

Run it once before the benchmarks of Node.js and Python:

    uv run --project benchmarks/python python benchmarks/python/prepare_inputs.py

The files go to benchmarks/inputs, which Git ignores. The script checks the
SHA-256 of each download. FFmpeg encodes the generated audio. Pillow makes
the other images with libjpeg-turbo and zlib. The gzip, tarfile, and zipfile
modules of Python make the other archives.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import json
import shutil
import subprocess
import tarfile
import tempfile
import urllib.request
import zipfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageOps
from skimage import data

INPUTS = Path(__file__).resolve().parent.parent / "inputs"

# "San Juan Valley" by Wilfredo Rodríguez, CC0, 4288 × 2848.
# https://commons.wikimedia.org/wiki/File:San_Juan_Valley.jpg
PHOTO_URL = "https://upload.wikimedia.org/wikipedia/commons/5/5a/San_Juan_Valley.jpg"
PHOTO_SHA256 = "9f0f4043dc944bdb2a32dd6bc86894516ecbe1339b9d21c4568c2f91b199c9fe"

# The PDF files. "Pro Git" (2nd edition) by Scott Chacon and Ben Straub
# (CC BY-NC-SA 3.0), 501 pages, from the release 2.1.450 of progit2. The
# TraceMonkey paper, 14 pages, from the test files of pdf.js (Apache-2.0).
PDF_FILES = {
    "progit.pdf": (
        "https://github.com/progit/progit2/releases/download/2.1.450/progit.pdf",
        "403f4051cdca2c585361d85f6e87d5dd87d8c544fc91dced007711babe81e8ef",
    ),
    "tracemonkey.pdf": (
        "https://raw.githubusercontent.com/mozilla/pdf.js/b2e1cb14d05866fd5a59d0b06bac549b76d82e50/test/pdfs/tracemonkey.pdf",
        "3662ff519e485810520552bf301d8c3b2b917fd2f83303f4965d7abed367e113",
    ),
}

# The fonts, from google/fonts (SIL Open Font License 1.1). Inter 4 is a
# Latin, Greek, and Cyrillic variable font with the axes opsz and wght. Noto
# Sans KR is a Korean variable font with the axis wght.
FONT_FILES = {
    "Inter.ttf": (
        "https://raw.githubusercontent.com/google/fonts/dbfdcd6cf817c18d0ea706577a40d9c490f2d821/ofl/inter/Inter%5Bopsz,wght%5D.ttf",
        "29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031",
    ),
    "NotoSansKR.ttf": (
        "https://raw.githubusercontent.com/google/fonts/b38c5c93af322c45f633e17ac440ec1e6c94d489/ofl/notosanskr/NotoSansKR%5Bwght%5D.ttf",
        "194018e6b2b293a7964f037b25c0249ce1418bc9ab3c971060a03aa57861e252",
    ),
}

# The npm tarballs of the archive guides (MIT and Apache-2.0 licenses).
# lodash has 1054 small files (1.4 MB). typescript has 132 files (24 MB),
# and the largest of them is 9 MB.
ARCHIVE_PACKAGES = {
    "lodash": (
        "https://registry.npmjs.org/lodash/-/lodash-4.17.21.tgz",
        "6a087ac9e5702a0c9d60fbcd48696012646ec8df1491dea472b150e79fcaf804",
    ),
    "typescript": (
        "https://registry.npmjs.org/typescript/-/typescript-5.9.3.tgz",
        "10e108c9cf7d5f2879053dff18515fb405abf2ccef63eaaf017d9c571687a1d3",
    ),
}


def download(url: str, path: Path, sha256: str) -> None:
    if path.exists() and hashlib.sha256(path.read_bytes()).hexdigest() == sha256:
        return
    request = urllib.request.Request(url, headers={"User-Agent": "anyfiles-benchmarks"})
    with urllib.request.urlopen(request) as response:
        body = response.read()
    digest = hashlib.sha256(body).hexdigest()
    if digest != sha256:
        raise SystemExit(f"{url}: SHA-256 is {digest}, expected {sha256}")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(body)
    print(f"downloaded {path.relative_to(INPUTS)}")


def save(image: Image.Image, name: str, **options: object) -> None:
    path = INPUTS / name
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path, **options)
    print(f"wrote {name} ({path.stat().st_size // 1024} KiB)")


def cover(image: Image.Image, width: int, height: int) -> Image.Image:
    """Scale and crop the image to fill `width` × `height`."""
    return ImageOps.fit(image, (width, height), Image.Resampling.LANCZOS)


def photos() -> None:
    path = INPUTS / "download" / "san-juan-valley.jpg"
    download(PHOTO_URL, path, PHOTO_SHA256)
    photo = ImageOps.exif_transpose(Image.open(path)).convert("RGB")

    # jpeg-js guide.
    save(cover(photo, 1200, 800), "photo-1200x800-420.jpg", quality=85, subsampling="4:2:0")
    save(cover(photo, 2268, 1512), "photo-2268x1512-444.jpg", quality=90, subsampling="4:4:4")
    save(
        cover(photo, 3840, 2160),
        "photo-3840x2160-444-progressive.jpg",
        quality=90,
        subsampling="4:4:4",
        progressive=True,
    )

    # imagehash guide. The palette guides also use the PNG file.
    hd = cover(photo, 1920, 1080)
    save(hd, "photo-1920x1080.png")
    save(hd, "photo-1920x1080-q90.jpg", quality=90)


def ssim_pair() -> None:
    """The images of the SSIM guides: the astronaut photo of scikit-image,
    enlarged to 1920 × 1080, and its copy at JPEG quality 30."""
    base = Image.fromarray(data.astronaut()).convert("RGB")
    large = base.resize((1920, 1080), Image.Resampling.LANCZOS)
    save(large.convert("RGBA"), "astronaut-1920x1080.png")
    buffer = io.BytesIO()
    large.save(buffer, "JPEG", quality=30)
    buffer.seek(0)
    save(Image.open(buffer).convert("RGBA"), "astronaut-1920x1080-jpeg30.png")


def screenshot(changed: bool) -> Image.Image:
    """A synthetic 1920 × 1080 screenshot of a web page with text and boxes."""
    image = Image.new("RGBA", (1920, 1080), (255, 255, 255, 255))
    draw = ImageDraw.Draw(image)
    font = ImageFont.load_default(size=15)
    title = ImageFont.load_default(size=28)
    # Header and sidebar.
    draw.rectangle((0, 0, 1919, 63), fill=(36, 41, 47))
    draw.text((24, 16), "Dashboard", font=title, fill=(255, 255, 255))
    draw.rectangle((0, 64, 259, 1079), fill=(246, 248, 250))
    for i in range(14):
        draw.text((24, 92 + i * 36), f"Menu item {i + 1}", font=font, fill=(36, 41, 47))
    # Cards with text.
    rng = np.random.default_rng(7)
    words = "the quick brown fox jumps over a lazy dog while pixels move".split()
    for row in range(3):
        for col in range(3):
            x = 300 + col * 540
            y = 96 + row * 320
            draw.rounded_rectangle((x, y, x + 500, y + 290), 8, fill=(255, 255, 255), outline=(208, 215, 222))
            draw.text((x + 20, y + 16), f"Card {row * 3 + col + 1}", font=title, fill=(31, 35, 40))
            for line in range(8):
                text = " ".join(rng.choice(words, 7))
                if changed and row == 1 and col == 1 and line == 3:
                    text = text.upper()
                draw.text((x + 20, y + 64 + line * 22), text, font=font, fill=(87, 96, 106))
            color = (31, 136, 61)
            if changed and row == 2 and col == 0:
                color = (207, 34, 46)
            draw.rounded_rectangle((x + 20, y + 244, x + 140, y + 276), 6, fill=color)
            draw.text((x + 44, y + 250), "Action", font=font, fill=(255, 255, 255))
    return image


def screenshots() -> None:
    save(screenshot(False), "screenshot-a.png")
    save(screenshot(True), "screenshot-b.png")


def audio() -> None:
    """Encode a one-second tone in each format and attach a generated PNG where specified."""
    if not shutil.which("ffmpeg"):
        raise SystemExit("Audio input preparation requires ffmpeg. See benchmarks/README.md.")

    cases = json.loads((Path(__file__).resolve().parents[1] / "audio-tones-v1.json").read_text())
    dest = INPUTS / "audio-tones-v1"
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest) as work:
        cover = Path(work) / "cover.png"
        pixels = np.random.default_rng(7).integers(0, 256, (192, 192, 3), dtype=np.uint8)
        Image.fromarray(pixels).save(cover)
        for name, case in cases.items():
            command = [
                "ffmpeg", "-nostdin", "-loglevel", "error", "-f", "lavfi",
                "-i", "sine=frequency=440:sample_rate=48000:duration=1",
            ]
            if case.get("cover"):
                command += [
                    "-i", str(cover), "-map", "0:a", "-map", "1:v",
                    "-c:v", "copy", "-disposition:v", "attached_pic",
                    "-metadata:s:v", "comment=Cover (front)",
                ]
            output = Path(work) / name
            command += [
                "-c:a", case["codec"], "-bitexact",
                "-metadata", "title=Benchmark tone", "-metadata", "artist=anyfiles",
                str(output),
            ]
            subprocess.run(command, check=True)
            output.replace(dest / name)


def pdfs() -> None:
    for name, (url, sha256) in PDF_FILES.items():
        download(url, INPUTS / "pdf" / name, sha256)


def fonts() -> None:
    for name, (url, sha256) in FONT_FILES.items():
        download(url, INPUTS / "font" / name, sha256)


def archives() -> None:
    """Make the inputs of the archive guides from each npm tarball:

    - `<name>.tgz`: the tarball, as npm wrote it.
    - `<name>.tar`: the tarball without gzip.
    - `<name>.zip`: the same files as a ZIP archive with DEFLATE, level 6,
      written by the zipfile module of Python.
    - `<name>/`: the files of the tarball, extracted by the tarfile module
      of Python.
    """
    for name, (url, sha256) in ARCHIVE_PACKAGES.items():
        tgz = INPUTS / "archive" / f"{name}.tgz"
        download(url, tgz, sha256)
        tar = tgz.with_suffix(".tar")
        tar.write_bytes(gzip.decompress(tgz.read_bytes()))
        tree = INPUTS / "archive" / name
        shutil.rmtree(tree, ignore_errors=True)
        with tarfile.open(tar) as archive:
            archive.extractall(tree, filter="data")
        zip_path = tgz.with_suffix(".zip")
        with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
            for path in sorted(tree.rglob("*")):
                archive.write(path, path.relative_to(tree).as_posix())
        print(f"wrote archive/{name}.tar, archive/{name}.zip, and archive/{name}/")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skip-audio", action="store_true", help="Prepare the other inputs without FFmpeg.")
    args = parser.parse_args()
    photos()
    ssim_pair()
    screenshots()
    if not args.skip_audio:
        audio()
    pdfs()
    fonts()
    archives()


if __name__ == "__main__":
    main()
