---
office: patch
---

Reject an invalid XLSX limit in Node.js, for example `Infinity` or `NaN`, before the async readers buffer a source.
