from typing import get_type_hints

import pytest

from anyfiles_office import XlsxDataSheet, stream_xlsx_rows


def test_sheet_settings():
    assert "settings" in get_type_hints(XlsxDataSheet)
    for settings in ({"visibility": "visible"}, {"name": "outer"}):
        with stream_xlsx_rows([XlsxDataSheet("outer", [[1]], settings)]) as chunks:
            assert b"".join(chunks).startswith(b"PK")
    with pytest.raises(ValueError, match="settings.name"):
        stream_xlsx_rows([XlsxDataSheet("outer", [[1]], {"name": "inner"})])
