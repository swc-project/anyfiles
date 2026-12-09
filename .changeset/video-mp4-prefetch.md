---
video: patch
---

Count the first-packet reads of all MP4 tracks against one `probeSize` budget, as ffprobe does, and stop a forward-only `scan` of a fragmented MP4 from failing after the first samples of many tracks.
