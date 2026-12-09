---
anyfiles: patch
video: patch
---

Detect an MP4 file with a long `ftyp` box from a file or a stream the same way as from bytes in memory: video detection now reads the whole `ftyp` box and the header of the next box.
