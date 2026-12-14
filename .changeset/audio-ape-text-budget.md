---
audio: patch
---

Apply the tag limit, `maxTagBytes` (`max_tag_bytes` in Python), to the text values of APE tags and the copies that the reader keeps of them. An APE tag whose text values and copies go over the limit now gives a limit error.
