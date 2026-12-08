---
video: minor
---

Add `read_video_info`, `read_video_info_file`, `read_video_info_stream`, and `read_video_info_source` to `anyfiles-video`. They read the container metadata and the stream metadata of a video file from bytes, a file, a file object, or a `read` callable, without decoding media data, and take a `timeout`. Also add `FORMAT_SUPPORT`, `DEFAULT_MAX_HEADER_BYTES`, `DEFAULT_PROBE_SIZE`, the `VideoError` exception classes, and the frozen result classes.
