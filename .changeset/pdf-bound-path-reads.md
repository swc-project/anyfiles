---
pdf: patch
---

Limit the size of a PDF file that the functions read from a path to 1 GiB. A longer file, or a source that has no end, fails with `EFBIG` instead of filling memory.
