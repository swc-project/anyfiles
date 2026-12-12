import io
import tempfile

import pytest

import anyfiles_office as office


def test_disk_spool_cleanup_and_cursor_lifetime(tmp_path, monkeypatch):
    monkeypatch.setattr(tempfile, "tempdir", str(tmp_path))
    book = office.XlsxWorkbook()
    book.add_sheet("One").set("A1", "original")
    data = office.write_xlsx(book, options={"strings": "shared"})

    class Parts(io.BytesIO):
        def read(self, size):
            if self.tell():
                assert len(list(tmp_path.iterdir())) == 1
            return super().read(min(size, 512))

    assert office.read_xlsx(Parts(data), spool="disk").sheet(0).get("A1") == "original"
    office.inspect_xlsx(Parts(data), spool="disk")
    for scan in (office.scan_xlsx_rows, office.scan_xlsx_shared_strings, office.scan_xlsx_sheets):
        options = {"spool": "disk"}
        cursor = scan(Parts(data), options=options) if scan is office.scan_xlsx_sheets else scan(Parts(data), spool="disk")
        with cursor:
            [directory] = tmp_path.iterdir()
            assert (directory / "input").is_file()
            assert next(cursor) is not None
        assert not list(tmp_path.iterdir())
    assert list(office.scan_xlsx_rows(Parts(data), spool="disk"))
    assert not list(tmp_path.iterdir())
    with pytest.raises(office.XlsxDataError):
        office.scan_xlsx_rows(io.BytesIO(b"invalid"), spool="disk")
    assert not list(tmp_path.iterdir())
    with pytest.raises(office.XlsxDataError):
        office.read_xlsx(Parts(data), spool="disk", limits=office.XlsxLimits(max_input_bytes=600))
    assert not list(tmp_path.iterdir())


def test_auto_spills_only_above_threshold(tmp_path, monkeypatch):
    monkeypatch.setattr(tempfile, "tempdir", str(tmp_path))

    class Large(io.BytesIO):
        def read(self, size):
            if self.tell() == 4 << 20:
                assert not list(tmp_path.iterdir())
            elif self.tell() > 4 << 20:
                assert len(list(tmp_path.iterdir())) == 1
                raise OSError("interrupted")
            return super().read(size)

    with pytest.raises(OSError, match="interrupted"):
        office.read_xlsx(Large(bytes((4 << 20) + 1)))
    assert not list(tmp_path.iterdir())
