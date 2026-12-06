"""anyformat-image against imagehash and Pillow.

The results go to apps/docs/docs/guide/python/migrate-from-imagehash.mdx and
to bindings/python/image/README.md.
"""

from __future__ import annotations

import os
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import imagehash
from PIL import Image

import anyformat_image
from anyformat_image import HashSpec, RawImage
from measure import input_path, measure, report, versions

FILES = {
    "PNG": input_path("photo-1920x1080.png"),
    "JPEG": input_path("photo-1920x1080-q90.jpg"),
}
HASHES = [
    ("average_hash", imagehash.average_hash),
    ("phash", imagehash.phash),
    ("dhash", imagehash.dhash),
    ("whash", imagehash.whash),
    ("colorhash", imagehash.colorhash),
]
THREADS = os.cpu_count() or 1
COPIES = 96


def all_imagehash(path: Path) -> list[imagehash.ImageHash]:
    image = Image.open(path)
    image.load()
    return [fn(image) for _, fn in HASHES]


def all_anyformat(path: Path) -> list[anyformat_image.ImageHash]:
    specs = [HashSpec(name) for name, _ in HASHES]
    return anyformat_image.hash_image(path.read_bytes(), hashes=specs)


def decode_pillow(path: Path) -> Image.Image:
    image = Image.open(path)
    image.load()
    return image


def main() -> None:
    versions("anyformat-image", "imagehash", "pillow", "numpy", "scipy", "pywavelets")
    for kind, path in FILES.items():
        # `measure` calls the lambdas before the next iteration, so they can use `path`.
        data = path.read_bytes()
        report(
            f"{kind} file, {path.stat().st_size // 1024} KiB",
            measure(
                {
                    "phash, imagehash": lambda: imagehash.phash(Image.open(path)),
                    "phash, anyformat-image": lambda: anyformat_image.hash_image(path.read_bytes(), algorithm="phash"),
                    "colorhash, imagehash": lambda: imagehash.colorhash(Image.open(path)),
                    "colorhash, anyformat-image": lambda: anyformat_image.hash_image(
                        path.read_bytes(), algorithm="colorhash"
                    ),
                    "5 hashes, imagehash, one Image.open": lambda: all_imagehash(path),
                    "5 hashes, anyformat-image, hashes": lambda: all_anyformat(path),
                    "decode, Pillow": lambda: decode_pillow(path),
                    "decode, anyformat-image": lambda: anyformat_image.decode(data),
                }
            ),
        )

    # The phash of decoded pixels, without the decode.
    image = Image.open(FILES["PNG"]).convert("RGBA")
    raw = RawImage(image.width, image.height, image.tobytes())
    report(
        "phash of decoded pixels",
        measure(
            {
                "imagehash": lambda: imagehash.phash(image),
                "hash_image": lambda: anyformat_image.hash_image(raw, algorithm="phash"),
            }
        ),
    )

    # Many files in a thread pool.
    def imagehash_phash(path: Path) -> imagehash.ImageHash:
        return imagehash.phash(Image.open(path))

    def anyformat_phash(path: Path) -> anyformat_image.ImageHash:
        return anyformat_image.hash_image(path.read_bytes(), algorithm="phash")

    cases = {}
    with ThreadPoolExecutor(THREADS) as pool:
        for kind, path in FILES.items():
            paths = [path] * COPIES
            cases[f"{kind}, imagehash"] = lambda paths=paths: list(pool.map(imagehash_phash, paths))
            cases[f"{kind}, anyformat-image"] = lambda paths=paths: list(pool.map(anyformat_phash, paths))
        report(f"phash of {COPIES} copies, {THREADS} threads", measure(cases))


if __name__ == "__main__":
    main()
