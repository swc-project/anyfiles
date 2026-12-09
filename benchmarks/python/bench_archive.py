"""anyfiles-archive against the zipfile and tarfile modules of Python.

The results go to apps/docs/docs/guide/python/migrate-from-zipfile-and-tarfile.mdx.

The inputs are the npm tarballs of lodash (1054 small files) and typescript
(132 files, some larger than 8 MB), as `.tgz` files and as ZIP files that
zipfile wrote with DEFLATE level 6. Each case uses the code of the guide.
The cases that write files write to a new directory in `tempfile.gettempdir()`
and remove it at the end.
"""

from __future__ import annotations

import os
import shutil
import statistics
import tarfile
import tempfile
import time
import zipfile
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from anyfiles_archive import WriteEntry, create_archive_file, extract_archive, open_archive, scan_archive
from measure import input_path, measure, report, versions

NAMES = ["lodash", "typescript"]
THREADS = 4
CHUNK = 64 * 1024


class Pipe:
    """A file object without `seek`, as `sys.stdin.buffer` or an HTTP response."""

    def __init__(self, path: Path) -> None:
        self.file = path.open("rb")

    def read(self, n: int = -1) -> bytes:
        return self.file.read(n)

    def close(self) -> None:
        self.file.close()


# List the members: (name, size) of each member.
def zipfile_list(path: Path) -> list[tuple[str, int]]:
    with zipfile.ZipFile(path) as zf:
        return [(info.filename, info.file_size) for info in zf.infolist()]


def tarfile_list(path: Path) -> list[tuple[str, int]]:
    with tarfile.open(path) as tf:
        return [(member.name, member.size) for member in tf.getmembers()]


def anyfiles_list(path: Path) -> list[tuple[str, int]]:
    with open_archive(path) as archive:
        return [(entry.name, entry.size) for entry in archive.entries()]


# Read every regular file into memory. The result is the total size.
def zipfile_read_all(path: Path) -> int:
    with zipfile.ZipFile(path) as zf:
        return sum(len(zf.read(info)) for info in zf.infolist() if not info.is_dir())


def tarfile_read_all(path: Path) -> int:
    with tarfile.open(path) as tf:
        return sum(len(tf.extractfile(member).read()) for member in tf if member.isfile())


def anyfiles_read_all(path: Path) -> int:
    with open_archive(path) as archive:
        return sum(len(archive.read(entry.index)) for entry in archive.entries() if entry.kind == "file")


# Read every regular file in 4 threads. zipfile gets one ZipFile for each
# thread. anyfiles shares one reader.
def zipfile_read_all_threads(path: Path, pool: ThreadPoolExecutor) -> int:
    with zipfile.ZipFile(path) as zf:
        names = [info.filename for info in zf.infolist() if not info.is_dir()]

    def read(part: list[str]) -> int:
        with zipfile.ZipFile(path) as zf:
            return sum(len(zf.read(name)) for name in part)

    return sum(pool.map(read, [names[i::THREADS] for i in range(THREADS)]))


def anyfiles_read_all_threads(path: Path, pool: ThreadPoolExecutor) -> int:
    with open_archive(path) as archive:
        indices = [entry.index for entry in archive.entries() if entry.kind == "file"]

        def read(part: list[int]) -> int:
            return sum(len(archive.read(i)) for i in part)

        return sum(pool.map(read, [indices[i::THREADS] for i in range(THREADS)]))


# Read every regular file of a tar.gz stream that cannot seek.
def tarfile_stream(path: Path) -> int:
    source = Pipe(path)
    try:
        with tarfile.open(fileobj=source, mode="r|gz") as tf:
            return sum(len(tf.extractfile(member).read()) for member in tf if member.isfile())
    finally:
        source.close()


def anyfiles_stream(path: Path) -> int:
    source = Pipe(path)
    try:
        total = 0
        with scan_archive(source) as cursor:
            for entry in cursor:
                if entry.kind == "file":
                    with entry.stream() as member:
                        total += len(member.read())
        return total
    finally:
        source.close()


# Check the CRC-32 of every member.
def zipfile_testzip(path: Path) -> None:
    with zipfile.ZipFile(path) as zf:
        if zf.testzip() is not None:
            raise SystemExit(f"{path}: bad CRC")


def anyfiles_verify(path: Path) -> None:
    with open_archive(path) as archive:
        archive.verify()


# Extract all members.
def zipfile_extract(path: Path, dest: str) -> None:
    with zipfile.ZipFile(path) as zf:
        zf.extractall(dest)


def tarfile_extract(path: Path, dest: str) -> None:
    with tarfile.open(path) as tf:
        tf.extractall(dest, filter="data")


def anyfiles_extract(path: Path, dest: str) -> None:
    extract_archive(path, dest)


def anyfiles_reader_extract(path: Path, dest: str) -> None:
    with open_archive(path) as archive:
        archive.extract(dest)


# Create an archive of a directory. Both packages use DEFLATE level 6. The
# default level of tarfile is 9.
def zipfile_create(tree: Path, out: Path) -> None:
    shutil.make_archive(str(out.with_suffix("")), "zip", root_dir=tree.parent, base_dir=tree.name)


def tarfile_create(tree: Path, out: Path) -> None:
    with tarfile.open(out, "w:gz", compresslevel=6) as tf:
        tf.add(tree, arcname=tree.name)


def anyfiles_create(tree: Path, out: Path, format: str) -> None:
    create_archive_file(out, [WriteEntry(tree.name, path=tree)], format=format)


def measure_with_cleanup(
    cases: dict[str, Callable[[str], object]],
    *,
    runs: int = 5,
    min_calls: int = 5,
    min_seconds: float = 0.5,
    warmup: int = 2,
) -> dict[str, float]:
    """`measure` for cases that extract to a directory.

    Each call gets a new, empty directory. The script removes the directory
    after the call, and the time to remove it is not in the result.
    Otherwise, the method is the same as the method of `measure`.
    """
    root = tempfile.mkdtemp(prefix="bench-archive-")

    def call(fn: Callable[[str], object]) -> float:
        dest = os.path.join(root, "out")
        start = time.perf_counter()
        fn(dest)
        elapsed = time.perf_counter() - start
        shutil.rmtree(dest)
        return elapsed

    def run_once(fn: Callable[[str], object]) -> float:
        for _ in range(warmup):
            call(fn)
        times: list[float] = []
        while len(times) < min_calls or sum(times) < min_seconds:
            times.append(call(fn))
        return statistics.median(times) * 1000

    try:
        results: dict[str, list[float]] = {name: [] for name in cases}
        for _ in range(runs):
            for name, fn in cases.items():
                results[name].append(run_once(fn))
        return {name: statistics.median(values) for name, values in results.items()}
    finally:
        shutil.rmtree(root, ignore_errors=True)


def tree_of(root: str) -> list[tuple[str, bytes | None]]:
    """Return the relative path and the contents of each file under `root`."""
    base = Path(root)
    return sorted(
        (p.relative_to(base).as_posix(), p.read_bytes() if p.is_file() else None) for p in base.rglob("*")
    )


def check_results(archives: dict[str, dict[str, Path]], trees: dict[str, Path]) -> None:
    """Check that the packages give the same results before the measurement."""
    with ThreadPoolExecutor(THREADS) as pool:
        for name in NAMES:
            zip_path, tgz_path = archives[name]["zip"], archives[name]["tgz"]
            if zipfile_list(zip_path) != anyfiles_list(zip_path):
                raise SystemExit(f"{name}.zip: the member lists differ")
            if tarfile_list(tgz_path) != anyfiles_list(tgz_path):
                raise SystemExit(f"{name}.tgz: the member lists differ")
            size = zipfile_read_all(zip_path)
            for label, result in [
                ("anyfiles zip", anyfiles_read_all(zip_path)),
                ("tarfile", tarfile_read_all(tgz_path)),
                ("anyfiles tgz", anyfiles_read_all(tgz_path)),
                ("zipfile threads", zipfile_read_all_threads(zip_path, pool)),
                ("anyfiles threads", anyfiles_read_all_threads(zip_path, pool)),
                ("tarfile stream", tarfile_stream(tgz_path)),
                ("anyfiles stream", anyfiles_stream(tgz_path)),
            ]:
                if result != size:
                    raise SystemExit(f"{name} {label}: read {result} bytes, expected {size}")
            zipfile_testzip(zip_path)
            anyfiles_verify(zip_path)

    with tempfile.TemporaryDirectory(prefix="bench-archive-") as root:
        for name in NAMES:
            expected = tree_of(str(trees[name].parent))
            for ext, fns in [
                ("zip", [zipfile_extract, anyfiles_extract, anyfiles_reader_extract]),
                ("tgz", [tarfile_extract, anyfiles_extract, anyfiles_reader_extract]),
            ]:
                for fn in fns:
                    dest = os.path.join(root, "out")
                    fn(archives[name][ext], dest)
                    got = tree_of(dest)
                    # The ZIP files have an entry for each directory.
                    if [p for p in got if p[1] is not None] != [p for p in expected if p[1] is not None]:
                        raise SystemExit(f"{name}.{ext} {fn.__name__}: the extracted files differ")
                    shutil.rmtree(dest)

            tree = trees[name]
            files = {p for p in expected if p[1] is not None}
            for label, out, create in [
                ("zipfile", Path(root, "a.zip"), lambda t, o: zipfile_create(t, o)),
                ("anyfiles zip", Path(root, "b.zip"), lambda t, o: anyfiles_create(t, o, "zip")),
                ("tarfile", Path(root, "a.tar.gz"), lambda t, o: tarfile_create(t, o)),
                ("anyfiles tar.gz", Path(root, "b.tar.gz"), lambda t, o: anyfiles_create(t, o, "tar.gz")),
            ]:
                create(tree, out)
                dest = os.path.join(root, "out")
                if out.suffix == ".zip":
                    zipfile_extract(out, dest)
                else:
                    tarfile_extract(out, dest)
                if {p for p in tree_of(dest) if p[1] is not None} != files:
                    raise SystemExit(f"{name} {label}: the archive has other files")
                shutil.rmtree(dest)
                out.unlink()


def main() -> None:
    versions("anyfiles-archive")
    archives = {
        name: {ext: input_path("archive", f"{name}.{ext}") for ext in ("zip", "tgz")} for name in NAMES
    }
    trees = {name: input_path("archive", name, "package") for name in NAMES}
    check_results(archives, trees)

    for name in NAMES:
        zip_path, tgz_path = archives[name]["zip"], archives[name]["tgz"]
        report(
            f"List the members of {name}",
            measure(
                {
                    f"zipfile, {name}.zip": lambda: zipfile_list(zip_path),
                    f"open_archive, {name}.zip": lambda: anyfiles_list(zip_path),
                    f"tarfile, {name}.tgz": lambda: tarfile_list(tgz_path),
                    f"open_archive, {name}.tgz": lambda: anyfiles_list(tgz_path),
                }
            ),
        )

    for name in NAMES:
        zip_path, tgz_path = archives[name]["zip"], archives[name]["tgz"]
        report(
            f"Read every file of {name} into memory",
            measure(
                {
                    f"zipfile, {name}.zip": lambda: zipfile_read_all(zip_path),
                    f"open_archive, {name}.zip": lambda: anyfiles_read_all(zip_path),
                    f"tarfile, {name}.tgz": lambda: tarfile_read_all(tgz_path),
                    f"open_archive, {name}.tgz": lambda: anyfiles_read_all(tgz_path),
                }
            ),
        )

    with ThreadPoolExecutor(THREADS) as pool:
        for name in NAMES:
            zip_path = archives[name]["zip"]
            report(
                f"Read every file of {name}.zip into memory, {THREADS} threads",
                measure(
                    {
                        "zipfile": lambda: zipfile_read_all_threads(zip_path, pool),
                        "open_archive": lambda: anyfiles_read_all_threads(zip_path, pool),
                    }
                ),
            )

    for name in NAMES:
        tgz_path = archives[name]["tgz"]
        report(
            f"Read every file of {name}.tgz from a stream that cannot seek",
            measure(
                {
                    "tarfile, stream mode": lambda: tarfile_stream(tgz_path),
                    "scan_archive": lambda: anyfiles_stream(tgz_path),
                }
            ),
        )

    for name in NAMES:
        zip_path = archives[name]["zip"]
        report(
            f"Check the CRC-32 of every member of {name}.zip",
            measure(
                {
                    "ZipFile.testzip": lambda: zipfile_testzip(zip_path),
                    "ArchiveReader.verify": lambda: anyfiles_verify(zip_path),
                }
            ),
        )

    for name in NAMES:
        zip_path, tgz_path = archives[name]["zip"], archives[name]["tgz"]
        report(
            f"Extract all members of {name} to a new directory",
            measure_with_cleanup(
                {
                    f"zipfile extractall, {name}.zip": lambda d: zipfile_extract(zip_path, d),
                    f"extract_archive, {name}.zip": lambda d: anyfiles_extract(zip_path, d),
                    f"ArchiveReader.extract, {name}.zip": lambda d: anyfiles_reader_extract(zip_path, d),
                    f'tarfile extractall filter="data", {name}.tgz': lambda d: tarfile_extract(tgz_path, d),
                    f"extract_archive, {name}.tgz": lambda d: anyfiles_extract(tgz_path, d),
                    f"ArchiveReader.extract, {name}.tgz": lambda d: anyfiles_reader_extract(tgz_path, d),
                }
            ),
        )

    out_dir = Path(tempfile.mkdtemp(prefix="bench-archive-"))
    try:
        for name in NAMES:
            tree = trees[name]
            report(
                f"Create an archive of {name}/package, DEFLATE level 6",
                measure(
                    {
                        "shutil.make_archive, zip": lambda: zipfile_create(tree, out_dir / "a.zip"),
                        "create_archive_file, zip": lambda: anyfiles_create(tree, out_dir / "b.zip", "zip"),
                        "tarfile, tar.gz": lambda: tarfile_create(tree, out_dir / "a.tar.gz"),
                        "create_archive_file, tar.gz": lambda: anyfiles_create(tree, out_dir / "b.tar.gz", "tar.gz"),
                    }
                ),
            )
    finally:
        shutil.rmtree(out_dir, ignore_errors=True)


if __name__ == "__main__":
    main()
