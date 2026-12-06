"""The expected values of `remap_palette` (src/palette/indexed.rs), from
Pillow 13.0.0 `Image.remap_palette`.

    python3 -m venv venv && venv/bin/pip install pillow==13.0.0
    venv/bin/python remap_palette_pillow.py

Each line is `case -> (palette, indices)`: the RGBA palette of the result
and its indices, or `case -> dropped` when a pixel uses a color that `order`
leaves out (Pillow then gives the index 0), or `case -> shifted` when an
entry that is not less than the palette length comes before a valid entry
(Pillow then gives indices that do not match the palette). The Rust function
fails in both cases. `case -> index-error` is a Pillow `IndexError` for an
entry of 256 or more; the Rust function ignores it after the last valid
entry.
"""

from PIL import Image

from test_image import test_image

# The palette of 6 test colors and the indices of a 7 x 3 image. The colors
# are the pixels 8 to 13 of a photo test image of 14 x 1, with the alpha
# values 0, 64, 128, 200, 255, 0 when `alpha` is true.
def source(seed, alpha):
    _, _, data = test_image(seed, 14, 1, "photo")
    alphas = [0, 64, 128, 200, 255, 0] if alpha else [255] * 6
    palette = [[*data[i * 4 : i * 4 + 3], alphas[i - 8]] for i in range(8, 14)]
    indices = [(i * 7 + seed) % 6 for i in range(21)]
    return palette, indices


def run(seed, alpha, order):
    palette, indices = source(seed, alpha)
    im = Image.new("P", (7, 3))
    im.putpalette([c for color in palette for c in color], "RGBA")
    im.putdata(indices)
    if any(o >= len(palette) for o in order[: max((i + 1 for i, o in enumerate(order) if o < len(palette)), default=0)]):
        return "shifted"
    if any(i not in order for i in set(indices)):
        return "dropped"
    try:
        out = im.remap_palette(order)
    except IndexError:
        # An entry of 256 or more. The Rust function ignores it, as the other
        # entries that are not less than the palette length.
        return "index-error"
    flat = out.getpalette("RGBA")
    colors = [tuple(flat[i : i + 4]) for i in range(0, len(flat), 4)]
    return f"({colors}, {list(out.get_flattened_data())})"


cases = [
    (1, False, [5, 4, 3, 2, 1, 0]),
    (2, True, [1, 0, 2, 3, 4, 5]),
    (3, True, list(range(256))),
    (4, False, [0, 1, 2, 3, 4, 5, 0]),
    (5, True, [2, 2, 0, 1, 3, 4, 5]),
    (6, False, [5, 4, 3, 2, 1, 0, 9, 200]),
    (6, False, [5, 4, 3, 2, 1, 0, 9, 300]),
    (7, True, [0, 1, 2, 3, 4]),
    (8, False, [0, 1, 2, 9, 3, 4, 5]),
]
for seed, alpha, order in cases:
    print(f"({seed}, {alpha}, {order[:10]}{'...' if len(order) > 10 else ''}) -> {run(seed, alpha, order)}")
