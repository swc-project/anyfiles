"""Expected values of the 'exact' tests in `src/palette/algorithm/exact.rs`.

Needs Pillow 13.0.0. Run from this directory:

    PYTHONPATH=<dir with Pillow 13.0.0> python3 pillow_getcolors.py

Pillow `getcolors` gives the counts. The script sorts them by count, largest
first, with ties in first-seen order. Each row is `(image, alpha, colors,
length, palette hash, population hash)`, with the FNV-1a 64 hashes of the
colors as r, g, b, a bytes and of the counts as 8-byte little-endian
integers.
"""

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
    ("P1", False, 2147483647),
    ("P1", True, 2147483647),
    ("P1", False, 10),
    ("P2", False, 2147483647),
    ("F", False, 2147483647),
    ("F", False, 5),
    ("F1", False, 256),
    ("T", False, 256),
    ("A1", False, 2147483647),
    ("A1", True, 2147483647),
    ("A1", True, 3),
]


def fnv(data):
    h = 0xCBF29CE484222325
    for byte in data:
        h ^= byte
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def main():
    for name, alpha, colors in CASES:
        width, height, data = test_image(*IMAGES[name])
        im = Image.frombytes("RGBA", (width, height), data)
        if not alpha:
            im = im.convert("RGB")
        counts = {
            (c if alpha else c + (255,)): n
            for n, c in im.getcolors(width * height)
        }
        first_seen = {}
        step = 4 if alpha else 3
        raw = im.tobytes()
        for i in range(0, len(raw), step):
            c = tuple(raw[i : i + step]) + (() if alpha else (255,))
            first_seen.setdefault(c, len(first_seen))
        assert set(first_seen) == set(counts)
        order = sorted(counts, key=lambda c: (-counts[c], first_seen[c]))[:colors]
        pal = fnv(bytes(v for c in order for v in c))
        pop = fnv(b"".join(counts[c].to_bytes(8, "little") for c in order))
        a = "true" if alpha else "false"
        print(f'        ("{name}", {a}, {colors}, {len(order)}, 0x{pal:016x}, 0x{pop:016x}),')


if __name__ == "__main__":
    main()
