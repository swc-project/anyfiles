---
office: patch
---

Return an `ERR_XLSX_VALUE` error when an XLSX conditional-format rule cannot get a priority because an existing rule has the maximum priority. Before, this panicked or wrote priority 0.
