---
video: patch
anyfiles: patch
---

Python `detect` and `detect_prefix_len` of the video family and of `anyfiles` no longer copy a whole `bytearray` or `memoryview`, only the leading bytes that detection needs. Python `read_video_info` no longer copies a whole non-`bytes` buffer, only the ranges that the parser reads.
