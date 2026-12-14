---
office: patch
---

Reject `remove_sheet` in XLSX workbooks when a conditional-format formula on another worksheet still refers to the sheet. Before, the sheet was removed and the formula kept a dead reference.
