"""anyfiles-audio against tinytag and mutagen.

The results go to apps/docs/docs/guide/python/migrate-from-tinytag.mdx,
apps/docs/docs/guide/python/migrate-from-mutagen.mdx, and
bindings/python/audio/README.md.
"""

from __future__ import annotations

import json
import statistics
import time
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import mutagen
from tinytag import TinyTag

import anyfiles_audio
from measure import input_path, report, versions

CORPUS = Path(__file__).resolve().parents[1] / "audio-tones-v1.json"
FILES = [str(input_path("audio-tones-v1", name)) for name in json.loads(CORPUS.read_text())]
REPEAT = 50
RUNS = 5
THREADS = 4

CASES: dict[str, Callable[[str], object]] = {
    "TinyTag.get": lambda p: TinyTag.get(p),
    "TinyTag.get, image=True": lambda p: TinyTag.get(p, image=True),
    "mutagen.File": lambda p: mutagen.File(p),
    'read_audio_info_file, pictures="none"': lambda p: anyfiles_audio.read_audio_info_file(p, pictures="none"),
    'read_audio_info_file, pictures="info"': lambda p: anyfiles_audio.read_audio_info_file(p),
    'read_audio_info_file, pictures="data"': lambda p: anyfiles_audio.read_audio_info_file(p, pictures="data"),
}


def mean_time(fn: Callable[[str], object], pool: ThreadPoolExecutor | None) -> float:
    """Return the mean time to read one file, in microseconds."""
    work = FILES * REPEAT
    if pool is None:
        for path in FILES:
            fn(path)
        start = time.perf_counter()
        for path in work:
            fn(path)
    else:
        list(pool.map(fn, FILES))
        start = time.perf_counter()
        list(pool.map(fn, work, chunksize=8))
    return (time.perf_counter() - start) / len(work) * 1e6


def measure_all(pool: ThreadPoolExecutor | None) -> dict[str, float]:
    """Return the median of `RUNS` runs of each case. The cases run in turns."""
    results: dict[str, list[float]] = {name: [] for name in CASES}
    for _ in range(RUNS):
        for name, fn in CASES.items():
            results[name].append(mean_time(fn, pool))
    return {name: statistics.median(values) for name, values in results.items()}


def main() -> None:
    versions("anyfiles-audio", "tinytag", "mutagen")
    for fn in CASES.values():
        for path in FILES:
            assert fn(path) is not None, path
    print(f"audio-tones-v1, {len(FILES)} files")
    report("One thread", measure_all(None), "µs")
    with ThreadPoolExecutor(THREADS) as pool:
        report(f"{THREADS} threads", measure_all(pool), "µs")


if __name__ == "__main__":
    main()
