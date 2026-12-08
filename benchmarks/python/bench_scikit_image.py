"""anyfiles-image against the SSIM of scikit-image.

The results go to apps/docs/docs/guide/python/migrate-from-scikit-image.mdx
and to bindings/python/image/README.md.
"""

from __future__ import annotations

import json

import numpy as np
from PIL import Image
from skimage.metrics import structural_similarity

import anyfiles_image
from anyfiles_image import RawImage
from measure import ONE_THREAD, OTHER, input_path, measure, report, run_one_thread, run_other, versions

PATH_A = input_path("astronaut-1920x1080.png")
PATH_B = input_path("astronaut-1920x1080-jpeg30.png")
FILE_A = PATH_A.read_bytes()
FILE_B = PATH_B.read_bytes()
DECODED_A = anyfiles_image.decode(FILE_A)
DECODED_B = anyfiles_image.decode(FILE_B)
GRAY_A = np.asarray(Image.open(PATH_A).convert("L"))
GRAY_B = np.asarray(Image.open(PATH_B).convert("L"))
RGBA_A = np.frombuffer(DECODED_A.data, dtype=np.uint8).reshape(DECODED_A.height, DECODED_A.width, 4)
RGBA_B = np.frombuffer(DECODED_B.data, dtype=np.uint8).reshape(DECODED_B.height, DECODED_B.width, 4)

# The settings of `ssim`. See "Settings" in the guide.
SETTINGS = dict(gaussian_weights=True, sigma=1.5, use_sample_covariance=False, data_range=255)


def to_raw(pixels: np.ndarray) -> RawImage:
    """The function of "Compare NumPy arrays" in the guide."""
    height, width = pixels.shape[:2]
    rgba = np.empty((height, width, 4), dtype=np.uint8)
    rgba[..., :3] = pixels[..., None] if pixels.ndim == 2 else pixels
    rgba[..., 3] = 255
    return RawImage(width, height, rgba)


def luma(rgba: np.ndarray) -> np.ndarray:
    """The luma that `ssim` uses, for opaque pixels (BT.601)."""
    rgb = rgba[..., :3].astype(np.float64)
    return rgb[..., 0] * 0.299 + rgb[..., 1] * 0.587 + rgb[..., 2] * 0.114


def gray_files(**settings: object) -> float:
    a = np.asarray(Image.open(PATH_A).convert("L"))
    b = np.asarray(Image.open(PATH_B).convert("L"))
    return structural_similarity(a, b, **settings)


ANYFILES = {
    "gray arrays": lambda: anyfiles_image.ssim(to_raw(GRAY_A), to_raw(GRAY_B)),
    "decoded RGBA": lambda: anyfiles_image.ssim(DECODED_A, DECODED_B),
    "files": lambda: anyfiles_image.ssim(PATH_A.read_bytes(), PATH_B.read_bytes()),
}


def check() -> None:
    ours = anyfiles_image.ssim(FILE_A, FILE_B).ssim
    theirs = structural_similarity(luma(RGBA_A), luma(RGBA_B), **SETTINGS)
    assert abs(ours - theirs) < 1e-6, (ours, theirs)
    gray = anyfiles_image.ssim(to_raw(GRAY_A), to_raw(GRAY_B)).ssim
    assert abs(gray - structural_similarity(GRAY_A, GRAY_B, **SETTINGS)) < 1e-6
    print(f"ssim {ours:.4f}, scikit-image on the luma {theirs:.4f}")


# The cases of scikit-image run in a separate process. With anyfiles-image
# 0.2.3, many calls of `ssim` make the NumPy and SciPy code of the same
# process about 3.5 times slower. See
# https://github.com/swc-project/anyfiles-issues/issues/4.
SCIKIT_IMAGE = {
    "sk gray defaults": lambda: structural_similarity(GRAY_A, GRAY_B),
    "sk gray settings": lambda: structural_similarity(GRAY_A, GRAY_B, **SETTINGS),
    "sk luma settings": lambda: structural_similarity(luma(RGBA_A), luma(RGBA_B), **SETTINGS),
    "sk files defaults": gray_files,
    "sk files settings": lambda: gray_files(**SETTINGS),
}


def main() -> None:
    if ONE_THREAD:
        print(json.dumps(measure(ANYFILES)))
        return
    if OTHER:
        print(json.dumps(measure(SCIKIT_IMAGE)))
        return
    versions("anyfiles-image", "scikit-image", "numpy", "scipy", "pillow")
    single = run_one_thread(__file__)
    r = run_other(__file__)
    check()
    r |= measure(ANYFILES)
    report(
        "Gray uint8 arrays",
        {
            "scikit-image, defaults": r["sk gray defaults"],
            "scikit-image, ssim settings": r["sk gray settings"],
            "anyfiles-image, with to_raw": r["gray arrays"],
            "anyfiles-image, with to_raw, one thread": single["gray arrays"],
        },
    )
    report(
        "Decoded RGBA images",
        {
            "scikit-image, ssim settings, on the luma": r["sk luma settings"],
            "anyfiles-image": r["decoded RGBA"],
            "anyfiles-image, one thread": single["decoded RGBA"],
        },
    )
    report(
        "Decode two PNG files",
        {
            'Pillow convert("L"), scikit-image, defaults': r["sk files defaults"],
            'Pillow convert("L"), scikit-image, ssim settings': r["sk files settings"],
            "anyfiles-image": r["files"],
            "anyfiles-image, one thread": single["files"],
        },
    )


if __name__ == "__main__":
    main()
