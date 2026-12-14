---
pdf: patch
---

Python `detect`, `is_pdf`, and `detect_version` copy only the header prefix of a non-contiguous `memoryview`, not the whole view.
