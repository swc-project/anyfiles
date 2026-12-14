---
office: patch
---

Return a limit error (`ERR_XLSX_LIMIT`) when an editable workbook opens a chart whose declared cache extent is too large: more than 1,048,576 points in one cache, or more than 4,194,304 points in all the caches of one chart. Before, the reader allocated storage for the declared extent.
