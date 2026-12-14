---
pdf: patch
---

Python `is_pdf` and `detect_version` copy only the header prefix of a `bytearray` or `memoryview`, not the whole buffer. Python `detect` no longer copies a whole non-contiguous `memoryview`.
