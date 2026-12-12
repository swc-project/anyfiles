import io
import os
import zipfile

import pytest

from anyfiles_archive import ArchiveError, ArchiveLimits, WriteEntry, create_archive, extract_archive, open_archive


def test_indexed_selection_and_transform(tmp_path):
    data = create_archive([WriteEntry("a", data=b"a"), WriteEntry("b", data=b"b")], format="zip")
    with open_archive(io.BytesIO(data)) as reader:
        reader.extract(tmp_path, entries=[])
        with pytest.raises(ArchiveError):
            reader.extract(tmp_path, entries=[0, "missing"])
        assert not list(tmp_path.iterdir())

        seen = []
        def select(entry):
            reader.close()
            seen.append(entry.index)
            return {"name": "prefix/" + entry.name}
        reader.extract(tmp_path, entries=["b", 1, 0], map_entry=select, strip_components=1,
                       transform=lambda entry, src: [src.read().upper()])
    assert seen == [0, 1]
    assert (tmp_path / "b").read_bytes() == b"B"


def test_forward_extraction_and_collision(tmp_path):
    data = create_archive([WriteEntry("d/first", data=b"one"), WriteEntry("next", data=b"two")], format="tar")

    def transport():
        yield data[:1024]
        assert (tmp_path / "d/first").read_bytes() == b"one"
        yield data[1024:]

    extract_archive(transport(), tmp_path)
    with pytest.raises(FileExistsError):
        extract_archive(data, tmp_path)
    target = tmp_path / "d/first"
    target.write_bytes(b"old")
    for policy in ["skip", "keep-newer"]:
        extract_archive(data, tmp_path, if_exists=policy)
        assert target.read_bytes() == b"old"
    extract_archive(data, tmp_path, if_exists="replace")
    assert target.read_bytes() == b"one"


def test_original_integrity_and_transform_failure(tmp_path):
    data = b"x" * 130000
    file = io.BytesIO()
    with zipfile.ZipFile(file, "w") as z:
        z.writestr("a", data)
    zip_bytes = file.getvalue()
    target = tmp_path / "a"
    target.write_bytes(b"old")
    error = OSError("caller aborted")

    def fail(entry, source):
        yield source.read(3)
        raise error

    with pytest.raises(OSError) as exc:
        extract_archive(zip_bytes, tmp_path, if_exists="replace", transform=fail)
    assert exc.value is error and exc.value.filename is None
    with pytest.raises(ArchiveError) as exc:
        extract_archive(zip_bytes, tmp_path, if_exists="replace", limits=ArchiveLimits(max_entry_bytes=len(data)),
                        transform=lambda entry, source: [data, b"!"])
    assert exc.value.code == "LIMIT_EXCEEDED"
    corrupted = bytearray(zip_bytes)
    corrupted[zip_bytes.index(data) + len(data) - 1] ^= 1
    with open_archive(bytes(corrupted)) as reader, pytest.raises(ArchiveError) as exc:
        reader.extract(tmp_path, if_exists="replace", transform=lambda entry, source: [source.read(3)])
    assert exc.value.code == "INTEGRITY"
    assert list(tmp_path.iterdir()) == [target]
    assert target.read_bytes() == b"old"


def test_paths_before_stripping_and_after_mapping(tmp_path):
    for original, mapped in [("../file", "pkg/file"), ("pkg/file", "../file")]:
        file = io.BytesIO()
        with zipfile.ZipFile(file, "w") as z:
            z.writestr(original, b"body")
        with pytest.raises(ArchiveError) as exc:
            extract_archive(file.getvalue(), tmp_path, strip_components=1, map_entry=lambda e: {"name": mapped})
        assert exc.value.code == "UNSAFE_PATH"
    assert not list(tmp_path.iterdir())


@pytest.mark.skipif(os.name == "nt", reason="creating symbolic links requires privileges on Windows")
def test_safe_links_and_metadata(tmp_path):
    from datetime import datetime, timezone
    time = datetime(2020, 5, 6, tzinfo=timezone.utc)
    data = create_archive([
        WriteEntry("pkg/top", kind="symlink", target="d"),
        WriteEntry("pkg/hard", kind="hardlink", target="pkg/d/f"),
        WriteEntry("pkg/d/f", data=b"body", mode=0o4751),
        WriteEntry("pkg/dir", kind="directory", mtime=time),
        WriteEntry("pkg/dir/file", data=b"later"),
    ], format="tar.gz")
    with pytest.raises(ArchiveError) as exc:
        extract_archive(data, tmp_path / "reject")
    assert exc.value.code == "UNSAFE_PATH"
    dest = tmp_path / "dest"
    extract_archive(data, dest, links="safe", strip_components=1,
                    map_entry=lambda e: {"name": e.name.replace("pkg/d/", "pkg/sub/")})
    assert (dest / "top").readlink().as_posix() == "sub"
    assert (dest / "top/f").samefile(dest / "hard")
    assert (dest / "hard").stat().st_mode & 0o7777 == 0o751
    assert (dest / "dir").stat().st_mtime == time.timestamp()
    extract_archive(data, tmp_path / "skip", links="skip")
    assert not (tmp_path / "skip/pkg/top").is_symlink()


@pytest.mark.skipif(os.name == "nt", reason="creating symbolic links requires privileges on Windows")
def test_reject_existing_link(tmp_path):
    dest, outside = tmp_path / "dest", tmp_path / "outside"
    dest.mkdir()
    outside.mkdir()
    (dest / "d").symlink_to(outside, target_is_directory=True)
    data = create_archive([WriteEntry("d/file", data=b"inside")], format="tar")
    for path in (dest, dest / "d"):
        with pytest.raises(ArchiveError) as exc:
            extract_archive(data, path)
        assert exc.value.code == "UNSAFE_PATH"
    assert not list(outside.iterdir())


def test_extraction_report(tmp_path):
    from anyfiles_archive import ExtractionReport

    data = create_archive([WriteEntry(name, data=b"x") for name in ("a", "b", "c", "d")], format="zip")
    (tmp_path / "b").write_bytes(b"prior")
    report = ExtractionReport()

    def select(entry):
        if entry.name == "d":
            raise ValueError("stop")
        return False if entry.name == "c" else {}

    with pytest.raises(ValueError, match="stop"):
        extract_archive(data, tmp_path, if_exists="skip", report=report, map_entry=select,
                        transform=lambda entry, stream: [b"changed"])
    assert report.written == [0]
    assert report.bytes_written == 7
    assert report.skipped == [1, 2]
    assert report.failed == [3]
    selected = ExtractionReport()
    with open_archive(data) as reader:
        reader.extract(tmp_path, report=selected, entries=[3])
    assert selected.written == [3]
    assert selected.bytes_written == 1
