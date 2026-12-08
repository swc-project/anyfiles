---
anyfiles: patch
video: patch
---

Detect M2TS files, whose 192-byte packets start with a 4-byte timestamp, as `ts`. The video `detectPrefixLen` value changes from 565 to 581 bytes.
