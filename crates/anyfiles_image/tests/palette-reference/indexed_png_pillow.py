"""Checks that Pillow 13.0.0 reads the indexed PNG files of anyfiles with
the same palette and the same indices.

    python3 -m venv venv && venv/bin/pip install pillow==13.0.0
    mkdir out
    ANYFILES_INDEXED_PNG_DIR=$PWD/out cargo test -p anyfiles_image --lib \
        writes_indexed_png_files_for_pillow -- --ignored
    venv/bin/python indexed_png_pillow.py out

The Rust test writes `<name>.png` and `<name>.json` with the expected
palette (r, g, b, a) and indices. The script prints one line for each file
and fails when a file differs.
"""

import json
import sys
from pathlib import Path

from PIL import Image

failed = False
for path in sorted(Path(sys.argv[1]).glob("*.png")):
    expected = json.loads(path.with_suffix(".json").read_text())
    with Image.open(path) as im:
        im.load()
        assert im.mode == "P", im.mode
        # Pillow keeps the tRNS chunk in `info["transparency"]`: the bytes,
        # or the index when only one alpha is 0 and the others are 255.
        palette = im.getpalette("RGB")
        trns = im.info.get("transparency", b"")
        if isinstance(trns, int):
            trns = bytes([255] * trns + [0])
        colors = [
            [*palette[i * 3 : i * 3 + 3], trns[i] if i < len(trns) else 255]
            for i in range(len(palette) // 3)
        ]
        indices = list(im.get_flattened_data())
    same = colors == expected["palette"] and indices == expected["indices"]
    failed |= not same
    print(f"{path.name}: {len(colors)} colors, {'same' if same else 'DIFFERENT'}")
sys.exit(1 if failed else 0)
