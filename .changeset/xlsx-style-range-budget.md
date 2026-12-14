---
office: patch
---

Return a limit error when an XLSX style or named-style edit on a range would store more than `maxCells` cells in the worksheet, instead of allocating an entry for every empty cell of a very large range.
