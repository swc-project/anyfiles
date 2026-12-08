"""anyfiles-image against colorthief 0.2.1 on PyPI.

The results go to apps/docs/docs/guide/python/migrate-from-colorthief.mdx.
"""

from __future__ import annotations

import os
from concurrent.futures import ThreadPoolExecutor

from colorthief import ColorThief

import anyfiles_image
from measure import input_path, measure, report, versions

# Pillow and anyfiles-image decode this file to the same pixels, so the
# palettes are equal. See "Compatibility" in the guide.
PATH = input_path("photo-1920x1080.png")
THREADS = os.cpu_count() or 1
FILES = 24


def palette_colorthief(color_count: int = 10, quality: int = 10) -> list[tuple[int, int, int]]:
    return ColorThief(PATH).get_palette(color_count=color_count, quality=quality)


def palette_anyfiles(colors: int = 10, step: int = 10) -> list[anyfiles_image.PaletteColor]:
    return anyfiles_image.extract_palette(PATH.read_bytes(), preset="colorthief-py", colors=colors, step=step)


def check() -> None:
    for colors, step in [(10, 10), (5, 1)]:
        theirs = palette_colorthief(colors, step)
        ours = [c.rgb for c in palette_anyfiles(colors, step)]
        if theirs != ours:
            raise SystemExit(f"the palettes of {colors} colors with quality {step} are different")
    print("the palettes of colorthief and extract_palette are equal")


def main() -> None:
    versions("anyfiles-image", "colorthief", "pillow")
    check()

    report(
        "Palette of 10 colors, quality 10 (the defaults)",
        measure(
            {
                "colorthief get_palette": palette_colorthief,
                "anyfiles-image extract_palette": palette_anyfiles,
            },
            runs=3,
            min_calls=3,
        ),
    )

    # colorthief takes seconds for one call with quality 1.
    report(
        "Dominant color, quality 1",
        measure(
            {
                "colorthief get_color": lambda: ColorThief(PATH).get_color(quality=1),
                "anyfiles-image extract_palette": lambda: palette_anyfiles(5, 1)[0],
            },
            runs=3,
            min_calls=3,
        ),
    )

    with ThreadPoolExecutor(THREADS) as pool:
        report(
            f"Palettes of {FILES} files, {THREADS} threads",
            measure(
                {
                    "colorthief get_palette": lambda: list(
                        pool.map(lambda _: palette_colorthief(), range(FILES))
                    ),
                    "anyfiles-image extract_palette": lambda: list(
                        pool.map(lambda _: palette_anyfiles(), range(FILES))
                    ),
                },
                runs=3,
                min_calls=3,
            ),
        )


if __name__ == "__main__":
    main()
