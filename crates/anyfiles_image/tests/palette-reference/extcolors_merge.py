"""Expected values of the 'extcolors' tests in
`src/palette/algorithm/extcolors.rs`.

Needs extcolors 1.0.0, convcolors 2.2.0, and Pillow. Run from this
directory:

    PYTHONPATH=<dir with extcolors, convcolors, and Pillow> python3 extcolors_merge.py

Each row is `(images, tolerance, limit, length, hash, "r g b count" of the
first 3 colors)`. Several images joined by `+` are one row of pixels. The
hash is FNV-1a 64 of r, g, b, and the count as an 8-byte little-endian
integer of each color.
"""

import convcolors
import extcolors
from PIL import Image

from test_image import test_image

IMAGES = {
    "P1": (1, 64, 64, "photo"),
    "P2": (2, 200, 150, "photo"),
    "F": (4, 40, 40, "few-colors"),
    "F1": (5, 8, 8, "few-colors"),
    "T": (6, 1, 1, "photo"),
    "A1": (7, 64, 64, "alpha"),
}

CASES = [
    ("P1", 0, 2147483647),
    ("P1", 12, 2147483647),
    ("P1", 32, 2147483647),
    ("P1", 100, 2147483647),
    ("P1", 12, 12),
    ("P1", 2.5, 2147483647),
    ("P2", 12, 2147483647),
    ("P2", 32, 6),
    ("F", 0, 2147483647),
    ("F", 12, 2147483647),
    ("F", 100, 2147483647),
    ("F1", 32, 2147483647),
    ("T", 32, 2147483647),
    ("A1", 32, 2147483647),
    ("A1", 0, 5),
    ("P1+F", 32, 2147483647),
]


def fnv(data):
    h = 0xCBF29CE484222325
    for byte in data:
        h ^= byte
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def main():
    for names, tolerance, limit in CASES:
        data = b"".join(test_image(*IMAGES[name])[2] for name in names.split("+"))
        im = Image.frombytes("RGBA", (len(data) // 4, 1), data)
        colors, _ = extcolors.extract_from_image(im, tolerance, limit)
        h = fnv(b"".join(bytes(rgb) + n.to_bytes(8, "little") for rgb, n in colors))
        head = ", ".join(f"{r} {g} {b} {n}" for (r, g, b), n in colors[:3])
        print(f'        ("{names}", {float(tolerance)!r}, {limit}, {len(colors)}, 0x{h:016x}, "{head}"),')
    for rgb in [(255, 255, 255), (0, 0, 0), (12, 200, 99)]:
        print(rgb, [repr(v) for v in convcolors.rgb_to_lab(rgb)])


if __name__ == "__main__":
    main()
