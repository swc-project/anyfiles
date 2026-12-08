"""Timing helpers that the comparison benchmarks share.

The method is the same as in benchmarks/node/measure.mjs:

- One run of a case calls its function at least `min_calls` times and for at
  least `min_seconds`, after `warmup` calls. The result of the run is the
  median time of one call.
- The cases of a group run in turns: run 1 of each case, then run 2 of each
  case, and so on. The result of a case is the median of its `runs` runs.

Computers with two kinds of CPU cores, for example the performance cores and
the efficient cores of Intel CPUs, can move a process to a slower core. The
runs in turns and the median make one slow run less important.
"""

from __future__ import annotations

import json
import os
import statistics
import subprocess
import sys
import time
from collections.abc import Callable
from pathlib import Path

INPUTS = Path(__file__).resolve().parent.parent / "inputs"

# Set by `run_one_thread` in the child process.
ONE_THREAD = os.environ.get("ANYFILES_BENCH_ONE_THREAD") == "1"

# Set by `run_other` in the child process.
OTHER = os.environ.get("ANYFILES_BENCH_OTHER") == "1"


def input_path(*parts: str) -> Path:
    """Return the path of a file that prepare_inputs.py made."""
    path = INPUTS.joinpath(*parts)
    if not path.exists():
        sys.exit(f"{path} does not exist. Run prepare_inputs.py first.")
    return path


def run_once(fn: Callable[[], object], min_calls: int, min_seconds: float, warmup: int) -> float:
    """Return the median time of one call of `fn` in milliseconds."""
    for _ in range(warmup):
        fn()
    times = []
    start = time.perf_counter()
    while len(times) < min_calls or time.perf_counter() - start < min_seconds:
        t = time.perf_counter()
        fn()
        times.append(time.perf_counter() - t)
    return statistics.median(times) * 1000


def measure(
    cases: dict[str, Callable[[], object]],
    *,
    runs: int = 5,
    min_calls: int = 5,
    min_seconds: float = 0.5,
    warmup: int = 2,
) -> dict[str, float]:
    """Return the median time of one call of each case in milliseconds."""
    results: dict[str, list[float]] = {name: [] for name in cases}
    for _ in range(runs):
        for name, fn in cases.items():
            results[name].append(run_once(fn, min_calls, min_seconds, warmup))
    return {name: statistics.median(values) for name, values in results.items()}


def run_one_thread(script: str) -> dict[str, float]:
    """Run `script` again with `RAYON_NUM_THREADS=1` and return its results.

    The thread pool of the native module reads `RAYON_NUM_THREADS` only when it
    starts, so the measurement with one thread needs a new process. In that
    process, `ONE_THREAD` is true, and the script prints its results as JSON.
    """
    return _run_child(script, RAYON_NUM_THREADS="1", ANYFILES_BENCH_ONE_THREAD="1")


def run_other(script: str) -> dict[str, float]:
    """Run `script` again for the cases of the other package only.

    Use this when the calls of anyfiles in the same process change the time
    of the other package. In that process, `OTHER` is true, and the script
    prints its results as JSON.
    """
    return _run_child(script, ANYFILES_BENCH_OTHER="1")


def _run_child(script: str, **variables: str) -> dict[str, float]:
    env = dict(os.environ, **variables)
    out = subprocess.run(
        [sys.executable, script],
        env=env,
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout
    return json.loads(out)


def report(title: str, results: dict[str, float], unit: str = "ms") -> None:
    """Print the results as a Markdown table."""
    print(f"\n### {title}\n")
    width = max(len(k) for k in results)
    print(f"| {'Case':<{width}} | Time ({unit}) |")
    print(f"| {'-' * width} | {'-' * (7 + len(unit))} |")
    for key, value in results.items():
        print(f"| {key:<{width}} | {value:>{7 + len(unit)}.{1 if value >= 1 else 3}f} |")
    sys.stdout.flush()


def versions(*packages: str) -> None:
    """Print the versions of Python and of the packages."""
    from importlib.metadata import version

    parts = [f"Python {sys.version.split()[0]}"]
    parts += [f"{p} {version(p)}" for p in packages]
    print(", ".join(parts))
