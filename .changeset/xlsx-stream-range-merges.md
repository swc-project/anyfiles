---
office: patch
---

Apply `sheetRanges` to the merged ranges of a streamed XLSX worksheet. Keep merges inside the range, drop merges outside it, and reject merges that the range cuts, as the editable writer does. Copied span borders no longer add cells outside the range.
