---
office: patch
---

Fix XML processing instruction handling: the reader accepts targets that contain `:` or non-ASCII name characters, and the writer rejects invalid targets and XML-illegal characters.
