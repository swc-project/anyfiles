from anyfiles_office import XlsxFormula, XlsxWorkbook, read_xlsx, write_xlsx


def test_edits_can_invalidate_cached_results():
    original = XlsxWorkbook()
    sheet = original.add_sheet("Data")
    sheet.set("A1", 5)
    sheet.set("C1", XlsxFormula("A1*2", cached=10))
    book = read_xlsx(write_xlsx(original))
    assert not book.has_content_edits
    book.sheet(0).set((1, 1), 20)
    assert book.has_content_edits
    saved = write_xlsx(book, options={"formulas": "cachedValues"})
    assert read_xlsx(saved).sheet(0).get("C1") == 10
    assert book.has_content_edits
