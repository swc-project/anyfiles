---
image: patch
---

Python `detect` and `detect_prefix_len` no longer copy a whole `bytearray` or `memoryview`, only the leading bytes that detection needs. Python `read_image_info` no longer copies a whole non-`bytes` buffer, only the ranges that the parser reads. For a non-`bytes` buffer, `read_image_info` now has the same 16 MiB total read limit as `read_image_info_file`.
