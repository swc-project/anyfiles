---
anyfiles: minor
archive: minor
---

Add the archive family, `@swc/anyfiles-archive` and `anyfiles-archive`. It identifies ZIP, tar, gzip, bzip2, XZ, Zstandard, LZ4, 7z, and RAR files. The `detect` function of `@swc/anyfiles` and `anyfiles` also identifies these formats, in the new `archive` family. It tries the archive family after the font family and before the PDF family.
