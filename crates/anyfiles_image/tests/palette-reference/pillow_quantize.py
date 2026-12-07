"""Expected values of the Pillow quantizer tests in
`src/palette/algorithm/pillow/mod.rs`.

Needs Pillow 13.0.0 on Linux x86-64 (the manylinux wheel). Run from this
directory:

    PYTHONPATH=<dir with Pillow 13.0.0> python3 pillow_quantize.py

Each row is `(image, method, colors, alpha, kmeans, length, palette hash,
population hash, index hash)`. The hashes are FNV-1a 64 of the palette as
r, g, b, a bytes, of the populations as 8-byte little-endian integers, and of
the index bytes.
"""

import collections

from PIL import Image

from test_image import test_image

METHODS = {"MedianCut": 0, "MaxCoverage": 1, "Octree": 2}

IMAGES = {
    "P1": (1, 64, 64, "photo"),
    "P2": (2, 200, 150, "photo"),
    "P3": (3, 512, 512, "photo"),
    "F": (4, 40, 40, "few-colors"),
    "F1": (5, 8, 8, "few-colors"),
    "T": (6, 1, 1, "photo"),
    "A1": (7, 64, 64, "alpha"),
    "A2": (8, 300, 200, "alpha"),
}


def fnv(data):
    h = 0xCBF29CE484222325
    for byte in data:
        h ^= byte
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def pillow_image(width, height, data, alpha):
    im = Image.frombytes("RGBA", (width, height), data)
    return im if alpha else im.convert("RGB")


def run(width, height, data, method, colors, alpha, kmeans):
    im = pillow_image(width, height, data, alpha)
    q = im.quantize(colors, METHODS[method], kmeans)
    mode = q.palette.mode
    flat = q.getpalette(mode)
    step = len(mode)
    palette = []
    for i in range(0, len(flat), step):
        entry = flat[i : i + step]
        palette.append(tuple(entry) + ((255,) if step == 3 else ()))
    indices = q.tobytes()
    counts = collections.Counter(indices)
    populations = [counts.get(i, 0) for i in range(len(palette))]
    return palette, populations, indices


def row(name, method, colors, alpha, kmeans, palette, populations, indices):
    pal = fnv(bytes(v for c in palette for v in c))
    pop = fnv(b"".join(p.to_bytes(8, "little") for p in populations))
    idx = fnv(indices)
    a = "true" if alpha else "false"
    return (
        f'    ("{name}", Method::{method}, {colors}, {a}, {kmeans}, {len(palette)}, '
        f"0x{pal:016x}, 0x{pop:016x}, 0x{idx:016x}),"
    )


def cases():
    small = ["P1", "P2", "F", "F1", "T", "A1"]
    for name in small:
        for method in ["MedianCut", "MaxCoverage"]:
            for colors in [1, 2, 16, 64, 256]:
                for kmeans in [0, 1, 3]:
                    yield name, method, colors, False, kmeans
        for colors in [1, 2, 16, 64, 256]:
            yield name, "Octree", colors, False, 0
        yield name, "Octree", 16, False, 3
    for colors, kmeans in [(16, 0), (16, 3), (256, 0), (256, 3)]:
        yield "P3", "MedianCut", colors, False, kmeans
    for colors in [16, 256]:
        yield "P3", "MaxCoverage", colors, False, 0
        yield "P3", "Octree", colors, False, 0
    for name in ["A1", "A2", "P1", "F"]:
        for colors in [1, 2, 16, 64, 256]:
            yield name, "Octree", colors, True, 0


def main():
    images = {name: test_image(*spec) for name, spec in IMAGES.items()}
    print("const QUANTIZE_CASES: &[Case] = &[")
    for name, method, colors, alpha, kmeans in cases():
        result = run(*images[name], method, colors, alpha, kmeans)
        print(row(name, method, colors, alpha, kmeans, *result))
    print("];")

    # `build` of two images: the pixels of P1, then the pixels of F, as one row.
    _, _, p1 = images["P1"]
    _, _, f = images["F"]
    _, _, a1 = images["A1"]
    print("const BUILD_CASES: &[Case] = &[")
    for method, alpha, first in [
        ("MedianCut", False, p1),
        ("MaxCoverage", False, p1),
        ("Octree", False, p1),
        ("Octree", True, a1),
    ]:
        data = first + f
        result = run(len(data) // 4, 1, data, method, 16, alpha, 0)
        print(row("P1+F" if first is p1 else "A1+F", method, 16, alpha, 0, *result))
    print("];")

    # Small palettes in full.
    for name, method, colors, alpha, kmeans in [
        ("F", "MedianCut", 16, False, 0),
        ("F", "MaxCoverage", 16, False, 0),
        ("F", "MaxCoverage", 16, False, 1),
        ("F", "Octree", 16, False, 0),
        ("P1", "MedianCut", 2, False, 0),
        ("A1", "Octree", 2, True, 0),
    ]:
        palette, populations, _ = run(*images[name], method, colors, alpha, kmeans)
        print(f"{name} {method} {colors} alpha={alpha} kmeans={kmeans}")
        print("    " + ", ".join(f"({r}, {g}, {b}, {a})" for r, g, b, a in palette))
        print("    " + ", ".join(str(p) for p in populations))


if __name__ == "__main__":
    main()
