---
office: patch
---

Check `max_input_bytes` before the Python XLSX readers copy a `bytearray` or `memoryview` source, so that an oversized buffer is rejected without a second allocation.
