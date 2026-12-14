---
audio: patch
---

Apply the ID3v2 text, genre, and picture data limits to all the ID3v2 tags of a file together, not to each tag. The picture data that the tags keep now also counts against `maxTagBytes` (`max_tag_bytes` in Python). A file whose tags together go over the limit now gives a limit error.
