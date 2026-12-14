---
office: patch
---

Fail when an OOXML package writer receives `/[Content_Types].xml` or `/_rels/.rels` as an ordinary part. The package no longer reports success and then fails to reopen with a duplicate entry.
