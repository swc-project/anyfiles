---
office: patch
---

Reject an invalid XLSX limit before any source is read, in the Python `read_xlsx`, `inspect_xlsx`, and `scan_xlsx_*` functions. A limit that is not a number raises `TypeError`. `math.inf`, `math.nan`, a negative number, a number with a fraction, or a number of 2^64 or more raises `XlsxDataError`. A float with an integer value is used as an `int`. Before, a stream source could be read to its end before an infinite limit failed, and a negative or fractional limit was replaced by the default.
