---
office: patch
---

Check `maxInputBytes` before the Node.js XLSX byte APIs copy their input, so that an oversized buffer is rejected without a second allocation.
