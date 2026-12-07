"""Expected values of the 'colorthief-py' MMCQ tests in `src/palette/algorithm/mmcq.rs`.

The script needs colorthief 0.2.1 (`pip install colorthief==0.2.1`, which
also installs Pillow). Run it with `python3 mmcq.py` from this directory. It
prints the Rust constants. The cases are those of `mmcq.mjs`.
"""

from colorthief import MMCQ

from test_image import test_image

IMAGES = {
    "photo": test_image(1, 97, 61, "photo"),
    "few": test_image(2, 50, 40, "few-colors"),
    "alpha": test_image(3, 64, 64, "alpha"),
    "large": test_image(4, 300, 200, "photo"),
}


def samples(image, step, min_alpha, white):
    """The pixels of `createPixelArray` of colorthief 3.5."""
    width, height, data = image
    out = []
    for i in range(0, width * height, step):
        r, g, b, a = data[i * 4 : i * 4 + 4]
        if a < min_alpha:
            continue
        if r > white and g > white and b > white:
            continue
        out.append((r, g, b))
    return out


CASES = {
    "photo-all": samples(IMAGES["photo"], 1, 0, 255),
    "photo-ct": samples(IMAGES["photo"], 10, 125, 250),
    "few-all": samples(IMAGES["few"], 1, 0, 255),
    "few-ct": samples(IMAGES["few"], 10, 125, 250),
    "alpha-ct": samples(IMAGES["alpha"], 1, 125, 250),
    "large-ct": samples(IMAGES["large"], 10, 125, 250),
    "large-all": samples(IMAGES["large"], 1, 0, 255),
    "two-images": samples(IMAGES["photo"], 10, 125, 250) + samples(IMAGES["few"], 1, 0, 255),
    "one-pixel": [(10, 200, 30)],
    "one-color": [(255, 0, 128)] * 50,
    "three-colors": [[(0, 0, 0), (250, 250, 250), (7, 100, 255)][i % 3] for i in range(30)],
    "top-cell": [(255 if i % 2 else 248, (i * 37) % 256, (i * 91) % 256) for i in range(40)],
}

COLORS = [2, 5, 10, 16, 64, 256]


def fnv(palette):
    """FNV-1a of r, g, b, and the population (4 bytes, little endian) of each color."""
    h = 0x811C9DC5
    for r, g, b, p in palette:
        for byte in (r, g, b, *p.to_bytes(4, "little")):
            h ^= byte
            h = (h * 0x01000193) & 0xFFFFFFFF
    return h


def main():
    print("// variant, case, colors, number of colors, hash")
    for name, pixels in CASES.items():
        for colors in COLORS:
            cmap = MMCQ.quantize(pixels, colors)
            palette = cmap.palette
            counts = [vb["vbox"].count for vb in cmap.vboxes.contents]
            if any(v > 255 for c in palette for v in c):
                print(f"// colorthief-py {name} {colors}: a channel above 255 is clamped")
            clamped = [(*(min(v, 255) for v in c), p) for c, p in zip(palette, counts)]
            print(f'("colorthief-py", "{name}", {colors}, {len(palette)}, {fnv(clamped):#010x}),')
    cmap = MMCQ.quantize(CASES["photo-ct"], 5)
    counts = [vb["vbox"].count for vb in cmap.vboxes.contents]
    print(f"// photo-ct with 5 colors: {[(*c, p) for c, p in zip(cmap.palette, counts)]}")


if __name__ == "__main__":
    main()
