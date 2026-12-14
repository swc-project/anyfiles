---
office: patch
---

Reject OPC part names whose percent-decoded segments are empty, `.`, `..`, end with a dot, or contain `?` or `#`. A saved package no longer fails to reopen because of such a name.
