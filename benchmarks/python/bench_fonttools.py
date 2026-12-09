"""anyfiles-font against fontTools.

The results go to apps/docs/docs/guide/python/migrate-from-fonttools.mdx.

The fontTools cases use the code of the guide. Each case reads the font from
its path. fontTools keeps a default list of layout features, and
`subset_font` keeps all features by default, so the anyfiles subset cases
pass the list of fontTools in `features`. Then both packages keep the same
glyphs.
"""

from __future__ import annotations

import io
from concurrent.futures import ThreadPoolExecutor

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

import anyfiles_font
from measure import input_path, measure, report, versions

INTER = str(input_path("font", "Inter.ttf"))
NOTO_KR = str(input_path("font", "NotoSansKR.ttf"))

# The 95 printable ASCII characters.
LATIN = "".join(chr(c) for c in range(0x20, 0x7F))
# Article 1 of the Universal Declaration of Human Rights in Korean.
KOREAN = (
    "모든 인간은 태어날 때부터 자유로우며 그 존엄과 권리에 있어 동등하다. "
    "인간은 천부적으로 이성과 양심을 부여받았으며 서로 형제애의 정신으로 "
    "행동하여야 한다."
)
# The default value of the `layout_features` option of fontTools.
FONTTOOLS_FEATURES = subset.Options().layout_features
AXES = {"wght": 700, "opsz": 14}
THREADS = 4
CALLS = 8


def save(font: TTFont) -> bytes:
    out = io.BytesIO()
    font.save(out)
    return out.getvalue()


def fonttools_subset(path: str, text: str) -> bytes:
    font = TTFont(path)
    subsetter = subset.Subsetter()
    subsetter.populate(text=text)
    subsetter.subset(font)
    font.flavor = "woff2"
    return save(font)


def anyfiles_subset(path: str, text: str) -> bytes:
    return anyfiles_font.subset_font(path, text=text, features=FONTTOOLS_FEATURES, format="woff2")


def fonttools_convert(path: str) -> bytes:
    font = TTFont(path)
    font.flavor = "woff2"
    return save(font)


def anyfiles_convert(path: str) -> bytes:
    return anyfiles_font.convert_font(path, format="woff2")


def fonttools_instance(path: str) -> bytes:
    return save(instancer.instantiateVariableFont(TTFont(path), AXES))


def anyfiles_instance(path: str) -> bytes:
    # fontTools keeps the outline of .notdef, so keep it here too.
    return anyfiles_font.subset_font(
        path, all_glyphs=True, axes=AXES, notdef_outline=True, format="sfnt"
    )


def load(data: bytes) -> TTFont:
    return TTFont(io.BytesIO(data))


def check_subset(name: str, ft: bytes, af: bytes, text: str) -> None:
    """Check that both subsets are WOFF2 files with the same glyphs."""
    counts = []
    for data in (ft, af):
        font = load(data)
        if font.flavor != "woff2":
            raise SystemExit(f"{name}: the flavor is {font.flavor}")
        cmap = font.getBestCmap()
        missing = [c for c in text if ord(c) not in cmap]
        if missing:
            raise SystemExit(f"{name}: the cmap does not have {missing}")
        counts.append(len(font.getGlyphOrder()))
    if counts[0] != counts[1]:
        raise SystemExit(f"{name}: {counts[0]} and {counts[1]} glyphs")


def check_convert(path: str, ft: bytes, af: bytes) -> None:
    """Check that both WOFF2 files decode to the tables of the source."""
    source = TTFont(path)
    for data in (ft, af):
        font = load(data)
        if font.flavor != "woff2" or sorted(font.keys()) != sorted(source.keys()):
            raise SystemExit("convert: the tables differ")
        # head changes: its checksum depends on the table offsets.
        for tag in source.keys():
            if tag not in ("GlyphOrder", "head") and font.getTableData(tag) != source.getTableData(tag):
                raise SystemExit(f"convert: the {tag} table differs")


def check_instance(ft: bytes, af: bytes) -> None:
    """Check that both static fonts have the same outlines and advances."""
    a, b = load(ft), load(af)
    if "fvar" in a or "fvar" in b:
        raise SystemExit("instance: the font is not static")
    names_a, names_b = a.getGlyphOrder(), b.getGlyphOrder()
    if len(names_a) != len(names_b):
        raise SystemExit("instance: the glyph counts differ")
    for x, y in zip(names_a, names_b):
        if a["hmtx"][x] != b["hmtx"][y]:
            raise SystemExit(f"instance: the advance of {x} differs")
        if list(a["glyf"][x].getCoordinates(a["glyf"])[0]) != list(b["glyf"][y].getCoordinates(b["glyf"])[0]):
            raise SystemExit(f"instance: the outline of {x} differs")


def sizes(results: dict[str, bytes]) -> None:
    print("\n### Output sizes\n")
    width = max(len(k) for k in results)
    print(f"| {'Output':<{width}} | Bytes   |")
    print(f"| {'-' * width} | ------- |")
    for key, data in results.items():
        print(f"| {key:<{width}} | {len(data):>7} |")


def main() -> None:
    versions("anyfiles-font", "fonttools", "brotli")

    outputs = {
        "Latin subset, fontTools": fonttools_subset(INTER, LATIN),
        "Latin subset, subset_font": anyfiles_subset(INTER, LATIN),
        "Korean subset, fontTools": fonttools_subset(NOTO_KR, KOREAN),
        "Korean subset, subset_font": anyfiles_subset(NOTO_KR, KOREAN),
        "Inter WOFF2, fontTools": fonttools_convert(INTER),
        "Inter WOFF2, convert_font": anyfiles_convert(INTER),
        "Static instance, fontTools": fonttools_instance(INTER),
        "Static instance, subset_font": anyfiles_instance(INTER),
    }
    values = list(outputs.values())
    check_subset("Latin", values[0], values[1], LATIN)
    check_subset("Korean", values[2], values[3], KOREAN)
    check_convert(INTER, values[4], values[5])
    check_instance(values[6], values[7])
    sizes(outputs)

    report(
        f"Subset Inter to {len(LATIN)} Latin characters, WOFF2",
        measure(
            {
                "fontTools": lambda: fonttools_subset(INTER, LATIN),
                "subset_font": lambda: anyfiles_subset(INTER, LATIN),
            }
        ),
    )
    report(
        f"Subset Noto Sans KR to a Korean paragraph ({len(set(KOREAN))} characters), WOFF2",
        measure(
            {
                "fontTools": lambda: fonttools_subset(NOTO_KR, KOREAN),
                "subset_font": lambda: anyfiles_subset(NOTO_KR, KOREAN),
            }
        ),
    )
    # fontTools takes more than a second for each call of these two groups, so
    # they have 3 runs of at least 3 calls.
    report(
        "Convert Inter from TTF to WOFF2",
        measure(
            {
                "fontTools": lambda: fonttools_convert(INTER),
                "convert_font": lambda: anyfiles_convert(INTER),
            },
            runs=3,
            min_calls=3,
            warmup=1,
        ),
    )
    report(
        "Pin the axes of Inter to a static TTF",
        measure(
            {
                "fontTools instancer": lambda: fonttools_instance(INTER),
                "subset_font": lambda: anyfiles_instance(INTER),
            },
            runs=3,
            min_calls=3,
            warmup=1,
        ),
    )

    # The Korean subset, CALLS times in a pool of THREADS threads. The value is
    # the time of all calls divided by CALLS.
    with ThreadPoolExecutor(THREADS) as pool:
        results = measure(
            {
                "fontTools": lambda: list(pool.map(lambda _: fonttools_subset(NOTO_KR, KOREAN), range(CALLS))),
                "subset_font": lambda: list(pool.map(lambda _: anyfiles_subset(NOTO_KR, KOREAN), range(CALLS))),
            },
            runs=3,
            min_calls=3,
            warmup=1,
        )
    report(
        f"Korean subset, {CALLS} calls in {THREADS} threads, time for each call",
        {name: value / CALLS for name, value in results.items()},
    )


if __name__ == "__main__":
    main()
