"""anyfiles-image against colorgram.py 1.2.0 and extcolors 1.0.0.

The results go to
apps/docs/docs/guide/python/migrate-from-colorgram-and-extcolors.mdx.
"""

from __future__ import annotations

import colorgram
import extcolors

import anyfiles_image
from measure import input_path, measure, report, versions

# Pillow and anyfiles-image decode this file to the same pixels, so the
# colors are equal. See "Compatibility" in the guide.
PATH = input_path("photo-1920x1080.png")


def colorgram_colors() -> list[tuple[tuple[int, int, int], float]]:
    return [(tuple(c.rgb), c.proportion) for c in colorgram.extract(PATH, 6)]


def extcolors_colors() -> list[tuple[tuple[int, int, int], int]]:
    colors, _ = extcolors.extract_from_path(PATH)
    return colors


def ours(preset: str, **options: object) -> list[anyfiles_image.PaletteColor]:
    return anyfiles_image.extract_palette(PATH.read_bytes(), preset=preset, **options)


def check() -> None:
    theirs = colorgram_colors()
    mine = [(tuple(c.rgb), c.proportion) for c in ours("colorgram", colors=6)]
    if [rgb for rgb, _ in theirs] != [rgb for rgb, _ in mine]:
        raise SystemExit("the colors of colorgram.py and extract_palette are different")
    theirs = extcolors_colors()
    mine = [(tuple(c.rgb), c.population) for c in ours("extcolors")]
    if theirs != mine:
        raise SystemExit("the colors of extcolors and extract_palette are different")
    print(f"the colors are equal; extcolors gives {len(theirs)} colors")


def main() -> None:
    versions("anyfiles-image", "colorgram.py", "extcolors", "pillow")
    check()

    # colorgram.py and extcolors take more than a second for one call.
    report(
        "6 colors of colorgram.py",
        measure(
            {
                "colorgram.py extract": colorgram_colors,
                "anyfiles-image extract_palette": lambda: ours("colorgram", colors=6),
            },
            runs=3,
            min_calls=3,
        ),
    )
    report(
        "Colors of extcolors (tolerance 32, no limit)",
        measure(
            {
                "extcolors extract_from_path": extcolors_colors,
                "anyfiles-image extract_palette": lambda: ours("extcolors"),
            },
            runs=3,
            min_calls=3,
        ),
    )


if __name__ == "__main__":
    main()
