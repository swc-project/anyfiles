"""Generates the imagehash fixtures of the anyformat_image crate.

The script writes the sample images (`*.png`), the expected hashes of
imagehash (`cases.tsv`), and the expected output of `scipy.fftpack.dct`
(`dct.tsv`). The hash functions of `anyformat_image` must give the same
results. Run it with the versions that the crate follows:

    uv run --no-project --python 3.12 \
        --with imagehash==4.3.2 --with pillow==13.0.0 --with scipy==1.18.1 \
        --with pywavelets==1.10.0 --with numpy==2.5.5 --with mpmath \
        python crates/anyformat_image/tests/fixtures/imagehash/generate.py

Run it on x86-64 Linux with glibc 2.39, on a CPU with FMA. glibc selects
another `sin` and `cos` for a CPU without FMA, and other platforms can round
the floating-point operations of SciPy differently.

The script also writes `src/hash/glibc_trig.rs`: the results of `sin` and
`cos` of glibc for the DCT twiddle arguments where glibc does not return
the correctly rounded result.
"""

from pathlib import Path

import math

import imagehash
import mpmath
import numpy as np
import scipy.fftpack
from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent


def rgba(array):
    return Image.fromarray(np.asarray(array, dtype=np.uint8), "RGBA")


def smooth(rng, width, height, cells=12):
    small = rng.integers(0, 256, (cells, cells, 4), dtype=np.uint8)
    small[..., 3] = 255
    return rgba(small).resize((width, height), Image.Resampling.BICUBIC)


def images():
    rng = np.random.default_rng(20261206)
    yield "noise.png", rgba(rng.integers(0, 256, (48, 64, 4)))

    x = np.linspace(0, 255, 300)
    y = np.linspace(0, 255, 200)
    gradient = np.zeros((200, 300, 4))
    gradient[..., 0] = x[None, :]
    gradient[..., 1] = y[:, None]
    gradient[..., 2] = 255 - x[None, :]
    gradient[..., 3] = 255
    yield "gradient.png", rgba(np.round(gradient))

    yield "solid.png", Image.new("RGBA", (50, 50), (200, 30, 30, 255))
    yield "tall.png", smooth(rng, 40, 300)
    yield "wide.png", smooth(rng, 300, 40)

    shapes = Image.new("RGBA", (128, 128), (255, 255, 255, 255))
    draw = ImageDraw.Draw(shapes)
    draw.rectangle((10, 10, 60, 50), fill=(0, 0, 0, 255))
    draw.ellipse((70, 20, 120, 90), fill=(30, 120, 220, 255))
    draw.rectangle((0, 100, 127, 127), fill=(128, 128, 128, 255))
    yield "shapes.png", shapes

    stripes = np.zeros((64, 64, 4))
    stripes[..., :3] = np.where((np.arange(64) // 8) % 2 == 0, 255, 0)[None, :, None]
    stripes[..., 3] = 255
    yield "stripes.png", rgba(stripes)

    yield "tiny.png", rgba(rng.integers(0, 256, (2, 3, 4)))
    yield "smooth.png", smooth(rng, 256, 256)
    yield "large.png", smooth(rng, 640, 480, cells=24)

    transparent = rng.integers(0, 256, (64, 64, 4))
    transparent[16:48, 16:48, :] = (40, 200, 90, 255)
    transparent[:16, :, 3] = 0
    yield "transparent.png", rgba(transparent)


HASHES = [
    ("average_hash", {}),
    ("average_hash", {"hash_size": 2}),
    ("average_hash", {"hash_size": 16}),
    ("average_hash", {"hash_size": 33}),
    ("phash", {}),
    ("phash", {"hash_size": 16}),
    ("phash", {"hash_size": 5}),
    ("phash", {"hash_size": 7, "highfreq_factor": 3}),
    ("phash", {"hash_size": 8, "highfreq_factor": 1}),
    ("phash", {"hash_size": 13, "highfreq_factor": 2}),
    ("phash", {"hash_size": 32}),
    ("phash", {"hash_size": 11, "highfreq_factor": 5}),
    ("phash_simple", {}),
    ("phash_simple", {"hash_size": 16, "highfreq_factor": 2}),
    ("phash_simple", {"hash_size": 5, "highfreq_factor": 3}),
    ("phash_simple", {"hash_size": 91, "highfreq_factor": 2}),
    ("dhash", {}),
    ("dhash", {"hash_size": 2}),
    ("dhash", {"hash_size": 16}),
    ("dhash", {"hash_size": 31}),
    ("dhash_vertical", {}),
    ("dhash_vertical", {"hash_size": 2}),
    ("dhash_vertical", {"hash_size": 16}),
    ("dhash_vertical", {"hash_size": 31}),
    ("whash", {}),
    ("whash", {"hash_size": 16}),
    ("whash", {"hash_size": 4, "image_scale": 64}),
    ("whash", {"remove_max_haar_ll": False}),
    ("whash", {"mode": "db4"}),
    ("whash", {"hash_size": 16, "mode": "db4"}),
    ("whash", {"mode": "db4", "remove_max_haar_ll": False}),
    ("whash", {"hash_size": 2, "image_scale": 4, "mode": "db4"}),
    ("whash", {"hash_size": 4, "image_scale": 4}),
    ("colorhash", {}),
    ("colorhash", {"binbits": 1}),
    ("colorhash", {"binbits": 8}),
    ("colorhash", {"binbits": 16}),
]


# Hashes with many bits, only for the images in BIG_IMAGES.
BIG_HASHES = [
    ("phash", {"hash_size": 127, "highfreq_factor": 1}),
    ("phash", {"hash_size": 131, "highfreq_factor": 2}),
    ("phash", {"hash_size": 100, "highfreq_factor": 10}),
    ("phash", {"hash_size": 256}),
    ("phash_simple", {"hash_size": 256}),
]
BIG_IMAGES = {"large.png", "shapes.png"}


def fnv1a(data):
    """FNV-1a, 64 bits."""
    value = 0xCBF29CE484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def options_text(options):
    return ";".join(f"{key}={value}" for key, value in options.items()) or "-"


def main():
    lines = ["# file\talgorithm\toptions\trows\tcolumns\thex"]
    for name, image in images():
        image.save(HERE / name)
        image = Image.open(HERE / name)
        image.load()
        assert image.mode == "RGBA"
        hashes = HASHES + (BIG_HASHES if name in BIG_IMAGES else [])
        for algorithm, options in hashes:
            result = getattr(imagehash, algorithm)(image, **options)
            rows, columns = result.hash.shape
            lines.append(f"{name}\t{algorithm}\t{options_text(options)}\t{rows}\t{columns}\t{result}")
    (HERE / "cases.tsv").write_text("\n".join(lines) + "\n")

    # The DCT of each length that the crate supports, for two inputs: the
    # FNV-1a hash of the little-endian bytes of the f64 results.
    lines = ["# length\tinput\tFNV-1a of the results"]
    lengths = [n for n in range(1, 1001) if all(p < 135 for p in prime_factors(n))] + [1024]
    for n in lengths:
        for kind, data in (
            ("ramp", np.array([(i * 37 + 11) % 256 for i in range(n)], dtype=np.float64)),
            ("constant", np.full(n, 7.0)),
        ):
            result = scipy.fftpack.dct(data)
            digest = fnv1a(result.astype("<f8").tobytes())
            lines.append(f"{n}\t{kind}\t{digest:016x}")
    (HERE / "dct.tsv").write_text("\n".join(lines) + "\n")
    write_glibc_trig(lengths)


def unity_angle(n):
    """`0.25L * pi / n` of ducc0: rounded to 64 bits (x87), then to 53 bits."""
    from fractions import Fraction

    def rounded(value, bits):
        exponent = 0
        while value >= 2:
            value /= 2
            exponent += 1
        while value < 1:
            value *= 2
            exponent -= 1
        scaled = value * (1 << (bits - 1))
        floor = scaled.numerator // scaled.denominator
        rest = scaled - floor
        if rest > Fraction(1, 2) or (rest == Fraction(1, 2) and floor % 2 == 1):
            floor += 1
        return Fraction(floor, 1 << (bits - 1)) * Fraction(2) ** exponent

    pi_ld = Fraction(0xC90FDAA22168C235, 1 << 62)
    return float(rounded(rounded(pi_ld / 4 / n, 64), 53))


def twiddle_arguments(n):
    """The arguments of `sin` and `cos` in `UnityRoots(n)` of ducc0."""
    nval = (n + 2) // 2
    shift = 1
    while (1 << shift) * (1 << shift) < nval:
        shift += 1
    mask = (1 << shift) - 1
    indices = list(range(1, mask + 1)) + [i * (mask + 1) for i in range(1, (nval + mask) // (mask + 1))]
    ang = unity_angle(n)
    arguments = set()
    for index in indices:
        x = index << 3
        if x >= 4 * n:
            x = 8 * n - x
        if x >= 2 * n:
            x -= 2 * n
        arguments.add((x if x < n else 2 * n - x) * ang)
    return arguments


def write_glibc_trig(lengths):
    mpmath.mp.prec = 200
    arguments = set()
    for n in lengths:
        arguments |= twiddle_arguments(n) | twiddle_arguments(4 * n)
    entries = []
    for x in sorted(arguments):
        sin, cos = math.sin(x), math.cos(x)
        if sin != float(mpmath.sin(mpmath.mpf(x))) or cos != float(mpmath.cos(mpmath.mpf(x))):
            bits = [np.float64(v).view(np.uint64) for v in (x, sin, cos)]
            entries.append("    ({}),".format(", ".join(f"0x{int(b):016x}" for b in bits)))
    path = HERE.parents[2] / "src/hash/glibc_trig.rs"
    path.write_text(
        "// Generated by tests/fixtures/imagehash/generate.py. Do not edit.\n"
        "\n"
        "/// The bits of `x`, `sin(x)`, and `cos(x)` of glibc 2.39 on x86-64 (the\n"
        "/// implementation for a CPU with FMA), for the DCT twiddle arguments\n"
        "/// where glibc does not round correctly. Sorted by `x`.\n"
        f"pub(super) const TABLE: [(u64, u64, u64); {len(entries)}] = [\n"
        + "\n".join(entries)
        + "\n];\n"
    )


def prime_factors(n):
    factors = []
    divisor = 2
    while divisor * divisor <= n:
        while n % divisor == 0:
            factors.append(divisor)
            n //= divisor
        divisor += 1
    if n > 1:
        factors.append(n)
    return factors


if __name__ == "__main__":
    main()
