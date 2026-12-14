---
pdf: patch
---

Limit the number of pages that one page selection can give to 4,194,304 (2^22), or to the page count when the document has more pages. A longer selection, for example from repeated page ranges, now fails with `ERR_INVALID_ARG_VALUE` in Node.js and `ValueError` in Python instead of exhausting memory. This applies to `parsePageRanges` (`parse_page_ranges` in Python) with a page count and to the functions that take a page selection.
