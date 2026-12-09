---
video: patch
---

Read the active SPS of an HEVC `active_parameter_sets` SEI message at the correct bit position, and reject an HEVC SPS with a picture side above 2147483647 pixels, as FFmpeg does, instead of overflowing.
