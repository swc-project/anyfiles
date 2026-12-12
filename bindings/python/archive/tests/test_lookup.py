import pytest

from anyfiles_archive import ArchiveError, WriteEntry, create_archive, open_archive


def test_indexed_lookup() -> None:
    data = create_archive([WriteEntry(name, data=b"x") for name in ("a", "b", "a")], format="zip")
    with open_archive(data) as reader:
        assert reader.entry("a").index == 2
        assert reader.entry(0).name == "a"
        assert reader.has("a") and not reader.has("missing") and not reader.has(3)
        with pytest.raises(TypeError):
            reader.has(True)
        assert [entry.index for entry in reader.find_all("a")] == [0, 2]
        assert reader.find_all("missing") == ()
        assert tuple(reader.iter_entries()) == reader.entries()
        entries = reader.iter_entries()
        assert next(entries).index == 0
    with pytest.raises(ArchiveError) as exc:
        next(entries)
    assert exc.value.code == "CLOSED"
