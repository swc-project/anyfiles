---
office: patch
---

Publish a streamed OOXML part as a ZIP64 entry in the automatic ZIP64 mode when it grows past the classic ZIP size limit. A streamed part larger than 1 MiB now gets a ZIP64 local header. A part that ends within 1 MiB stays a classic entry.
