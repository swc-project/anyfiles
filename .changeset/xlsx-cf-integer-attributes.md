---
office: patch
---

Return an `ERR_XLSX_VALUE` error when an XLSX conditional-format `rank`, `stdDev`, `minLength`, or `maxLength` value is not an integer in the range of its SpreadsheetML type, instead of saving an invalid attribute. When a file already has such a value, it is not kept.
