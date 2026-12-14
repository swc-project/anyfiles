---
office: patch
---

Reject an invalid XLSX limit in Node.js before any source is read, in the XLSX readers, inspectors, and scanners. A limit that is not a number gives a `TypeError` with the code `ERR_INVALID_ARG_TYPE`. `Infinity`, `NaN`, a negative number, a number with a fraction, or a number of 2^64 or more gives a `RangeError` with the code `ERR_OUT_OF_RANGE`. Before, the native code used the default limit for such a value, and the asynchronous readers could buffer a Blob or stream past that limit.
