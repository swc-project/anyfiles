---
office: patch
---

Reject an invalid XLSX limit, for example `math.inf`, `math.nan`, or a negative number, in the Python XLSX readers before they read a stream source.
