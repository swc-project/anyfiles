"""anyfiles-image against Pillow quantize and imagequant.

The results go to apps/docs/docs/guide/python/migrate-from-pillow-quantize.mdx
and apps/docs/docs/guide/python/migrate-from-imagequant.mdx.
"""

from __future__ import annotations

import io

import imagequant
import numpy as np
from PIL import Image

import anyfiles_image as ai
from measure import input_path, measure, report, versions

DATA = input_path("photo-1920x1080.png").read_bytes()
IMAGE = Image.open(io.BytesIO(DATA))
IMAGE.load()
WIDTH, HEIGHT = IMAGE.size
RGBA = IMAGE.convert("RGBA").tobytes()
RAW = ai.RawImage(WIDTH, HEIGHT, RGBA)
METHODS = {"median cut": (Image.Quantize.MEDIANCUT, "median-cut"), "octree": (Image.Quantize.FASTOCTREE, "octree")}


def strength(level: float) -> float:
    """The DitherOptions strength for an imagequant dithering_level (see the guide)."""
    return (1 - (1 - level) ** 2) * 15 / 16


def pillow_file(method: int, save: bool) -> object:
    q = Image.open(io.BytesIO(DATA)).quantize(16, method=method)
    if save:
        out = io.BytesIO()
        q.save(out, "PNG")
        return out.getvalue()
    return q


def anyfiles_file(algorithm: str, save: bool) -> object:
    output = ai.PngEncodeOptions() if save else None
    return ai.quantize(DATA, preset="pillow", colors=16, algorithm=algorithm, output=output)


def check_pillow() -> None:
    for name, (method, algorithm) in METHODS.items():
        theirs = pillow_file(method, save=False)
        ours = anyfiles_file(algorithm, save=False)
        palette = [v for c in ours.palette for v in c.rgb]
        if theirs.tobytes() != bytes(ours.data) or theirs.getpalette()[: len(palette)] != palette:
            raise SystemExit(f"the {name} results of Pillow and quantize are different")
    print("the palettes and the indices of Pillow and quantize are equal")


def error(indices: bytes, palette: np.ndarray) -> float:
    """The mean squared error of the RGBA channels against the input."""
    pixels = palette[np.frombuffer(indices, np.uint8)]
    source = np.frombuffer(RGBA, np.uint8).reshape(-1, 4)
    return float(np.mean((pixels.astype(np.float64) - source) ** 2))


def imagequant_raw(level: float, colors: int) -> tuple[bytes, list[int]]:
    return imagequant.quantize_raw_rgba_bytes(RGBA, WIDTH, HEIGHT, dithering_level=level, max_colors=colors)


def anyfiles_raw(level: float, colors: int) -> ai.IndexedImage:
    dither = ai.DitherOptions("floyd-steinberg", strength=strength(level)) if level else None
    return ai.quantize(RAW, colors=colors, dither=dither)


def main() -> None:
    versions("anyfiles-image", "pillow", "imagequant")
    check_pillow()

    for name, (method, algorithm) in METHODS.items():
        report(
            f"PNG file, 16 colors, {name}",
            measure(
                {
                    "Pillow open and quantize": lambda: pillow_file(method, save=False),
                    "anyfiles-image quantize": lambda: anyfiles_file(algorithm, save=False),
                    "Pillow open, quantize, and save PNG": lambda: pillow_file(method, save=True),
                    "anyfiles-image quantize to PNG": lambda: anyfiles_file(algorithm, save=True),
                }
            ),
        )

    cases = {"256 colors, dithering level 1.0 (the defaults)": (1.0, 256), "64 colors, no dithering": (0.0, 64)}
    for title, (level, colors) in cases.items():
        report(
            f"Raw RGBA, {title}",
            measure(
                {
                    "imagequant quantize_raw_rgba_bytes": lambda: imagequant_raw(level, colors),
                    "anyfiles-image quantize": lambda: anyfiles_raw(level, colors),
                }
            ),
        )

    # The results are not equal, so print the error of each result.
    print("\n### Mean squared error of the RGBA channels\n")
    print("| Case | imagequant | anyfiles-image |")
    print("| ---- | ---------- | -------------- |")
    for title, (level, colors) in cases.items():
        indices, flat = imagequant_raw(level, colors)
        theirs = error(indices, np.array(flat, np.uint8).reshape(-1, 4))
        q = anyfiles_raw(level, colors)
        ours = error(bytes(q.data), np.frombuffer(q.palette_data, np.uint8).reshape(-1, 4))
        print(f"| {title} | {theirs:.2f} | {ours:.2f} |")


if __name__ == "__main__":
    main()
