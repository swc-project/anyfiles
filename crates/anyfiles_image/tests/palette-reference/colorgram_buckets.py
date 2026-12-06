"""Expected values of the 'colorgram' tests in
`src/palette/algorithm/colorgram.rs`.

Needs colorgram.py 1.2.0 and Pillow. Run from this directory:

    PYTHONPATH=<dir with colorgram.py and Pillow> python3 colorgram_buckets.py

Each row is `(images, colors, "r g b count, ...")`. Several images joined by
`+` are one row of pixels. The script reads the bucket counts with the
functions that `colorgram.extract` calls, and checks that `extract` gives the
same colors and proportions.
"""

import colorgram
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
    ("P1", 12),
    ("P1", 64),
    ("P2", 6),
    ("P2", 1),
    ("F", 12),
    ("F", 5),
    ("F1", 12),
    ("T", 12),
    ("A1", 12),
    ("P1+F", 12),
]


def main():
    for names, colors in CASES:
        data = b"".join(test_image(*IMAGES[name])[2] for name in names.split("+"))
        im = Image.frombytes("RGBA", (len(data) // 4, 1), data).convert("RGB")
        samples = colorgram.colorgram.sample(im)
        used = colorgram.colorgram.pick_used(samples)
        used.sort(key=lambda x: x[0], reverse=True)
        top = used[: min(colors, len(used))]
        result = [
            (samples[i] // n, samples[i + 1] // n, samples[i + 2] // n, n) for n, i in top
        ]
        total = sum(n for n, _ in top)
        extracted = colorgram.extract(im, colors)
        assert [tuple(c.rgb) for c in extracted] == [r[:3] for r in result]
        assert [c.proportion for c in extracted] == [r[3] / total for r in result]
        text = ", ".join(f"{r} {g} {b} {n}" for r, g, b, n in result)
        print(f'        ("{names}", {colors}, "{text}"),')


if __name__ == "__main__":
    main()
