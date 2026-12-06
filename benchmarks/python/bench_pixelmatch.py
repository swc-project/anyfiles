"""anyformat-image against pixelmatch-py, Pillow, and pypng.

The results go to apps/docs/docs/guide/python/migrate-from-pixelmatch-py.mdx
and to bindings/python/image/README.md.
"""

from __future__ import annotations

import io
import json

import png
from PIL import Image
from pixelmatch import pixelmatch
from pixelmatch.contrib.PIL import pixelmatch as pixelmatch_pil

import anyformat_image
from anyformat_image import PngEncodeOptions, RawImage
from measure import ONE_THREAD, input_path, measure, report, run_one_thread, versions

PATH_A = input_path("screenshot-a.png")
PATH_B = input_path("screenshot-b.png")
FILE_A = PATH_A.read_bytes()
FILE_B = PATH_B.read_bytes()
RAW_A = anyformat_image.decode(FILE_A)
RAW_B = anyformat_image.decode(FILE_B)
WIDTH, HEIGHT = RAW_A.width, RAW_A.height
BYTES_A = bytes(RAW_A.data)
BYTES_B = bytes(RAW_B.data)


def compare_raw() -> int:
    result = anyformat_image.compare_images(
        RawImage(WIDTH, HEIGHT, BYTES_A),
        RawImage(WIDTH, HEIGHT, BYTES_B),
        algorithm="pixelmatch6",
        threshold=0.1,
        diff="raw",
    )
    return result.diff_pixels


def compare_files() -> bytes:
    result = anyformat_image.compare_images(
        PATH_A.read_bytes(),
        PATH_B.read_bytes(),
        algorithm="pixelmatch6",
        threshold=0.1,
        diff=PngEncodeOptions(),
    )
    return result.diff_encoded


ANYFORMAT = {
    "compare raw": compare_raw,
    "decode two files, compare, encode": compare_files,
}


def decode_pypng(data: bytes) -> bytes:
    _, _, rows, _ = png.Reader(bytes=data).asRGBA8()
    return b"".join(bytes(row) for row in rows)


def decode_pillow(data: bytes) -> bytes:
    return Image.open(io.BytesIO(data)).convert("RGBA").tobytes()


def encode_pypng(pixels: bytes) -> bytes:
    out = io.BytesIO()
    writer = png.Writer(WIDTH, HEIGHT, greyscale=False, alpha=True)
    stride = WIDTH * 4
    writer.write(out, (pixels[i : i + stride] for i in range(0, len(pixels), stride)))
    return out.getvalue()


def encode_pillow(pixels: bytes) -> bytes:
    out = io.BytesIO()
    Image.frombytes("RGBA", (WIDTH, HEIGHT), pixels).save(out, "PNG")
    return out.getvalue()


def encode_anyformat(pixels: bytes) -> bytes:
    return anyformat_image.encode(RawImage(WIDTH, HEIGHT, pixels), PngEncodeOptions())


def compare_pixelmatch_py() -> int:
    output = bytearray(len(BYTES_A))
    return pixelmatch(BYTES_A, BYTES_B, WIDTH, HEIGHT, output, threshold=0.1)


def compare_files_pixelmatch_py() -> bytes:
    img_a = Image.open(PATH_A)
    img_b = Image.open(PATH_B)
    img_diff = Image.new("RGBA", img_a.size)
    pixelmatch_pil(img_a, img_b, img_diff, threshold=0.1)
    out = io.BytesIO()
    img_diff.save(out, "PNG")
    return out.getvalue()


def check_compare() -> None:
    output = bytearray(len(BYTES_A))
    count = pixelmatch(BYTES_A, BYTES_B, WIDTH, HEIGHT, output, threshold=0.1)
    result = anyformat_image.compare_images(
        RawImage(WIDTH, HEIGHT, BYTES_A),
        RawImage(WIDTH, HEIGHT, BYTES_B),
        algorithm="pixelmatch6",
        threshold=0.1,
        diff="raw",
    )
    assert result.diff_pixels == count, (result.diff_pixels, count)
    assert bytes(result.diff_image.data) == bytes(output)
    print(f"{count} different pixels; the diff images are identical")


def check_codecs() -> None:
    assert decode_pypng(FILE_A) == decode_pillow(FILE_A) == BYTES_A
    for name, fn in [("pypng", encode_pypng), ("Pillow", encode_pillow), ("anyformat-image", encode_anyformat)]:
        encoded = fn(BYTES_A)
        assert decode_pillow(encoded) == BYTES_A
        print(f"PNG size, {name}: {len(encoded) // 1024} KiB")


def main() -> None:
    if ONE_THREAD:
        print(json.dumps(measure(ANYFORMAT)))
        return
    versions("anyformat-image", "pixelmatch", "pillow", "pypng")
    check_compare()
    single = run_one_thread(__file__)
    r = measure(ANYFORMAT)
    # pixelmatch-py takes more than a second for each call, so it has fewer
    # runs.
    r |= measure(
        {
            "pixelmatch-py": compare_pixelmatch_py,
            "pixelmatch-py files": compare_files_pixelmatch_py,
        },
        runs=3,
        min_calls=3,
    )
    report(
        "Compare raw images with a diff image",
        {
            "pixelmatch-py": r["pixelmatch-py"],
            "anyformat-image": r["compare raw"],
            "anyformat-image, one thread": single["compare raw"],
        },
    )
    report(
        "Decode two files, compare, encode the diff",
        {
            "pixelmatch-py (Pillow, contrib.PIL)": r["pixelmatch-py files"],
            "anyformat-image": r["decode two files, compare, encode"],
            "anyformat-image, one thread": single["decode two files, compare, encode"],
        },
    )
    check_codecs()
    report(
        "Decode PNG to RGBA",
        measure(
            {
                "pypng": lambda: decode_pypng(FILE_A),
                "Pillow": lambda: decode_pillow(FILE_A),
                "anyformat-image": lambda: anyformat_image.decode(FILE_A),
            }
        ),
    )
    report(
        "Encode PNG",
        measure(
            {
                "pypng": lambda: encode_pypng(BYTES_A),
                "Pillow": lambda: encode_pillow(BYTES_A),
                "anyformat-image": lambda: encode_anyformat(BYTES_A),
            }
        ),
    )

if __name__ == "__main__":
    main()
