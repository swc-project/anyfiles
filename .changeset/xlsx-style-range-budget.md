---
office: patch
---

Return a limit error when an XLSX style or named-style edit on a range would store more cells in the worksheet than the limit. The limit is `maxCells` for a worksheet that `readXlsx` opened, and 10,000,000 cells for a new worksheet. Before, the edit allocated an entry for every empty cell of a very large range.
