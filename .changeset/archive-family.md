---
anyfiles: minor
archive: minor
---

Add the archive family, `@swc/anyfiles-archive` and `anyfiles-archive`. It identifies ZIP, tar, gzip, bzip2, XZ, Zstandard, LZ4, 7z, and RAR files.

Breaking change in `@swc/anyfiles` and `anyfiles`: `detect` tries the new `archive` family after the font family and before the PDF family.

- `Family` has the new value `'archive'` (`"archive"` in Python). Code that handles every family, for example an exhaustive `switch` or `match`, must handle it.
- `detect` returns a result for the files of the archive family. Before, it returned `null` in Node.js and `None` in Python for them.
- A tar archive whose first entry is a PDF file is now `archive`/`tar`. Before, it was `pdf`.
- `supportedFormats` and `SUPPORTED_FORMATS` contain the formats of the archive family, between the font and PDF formats.
