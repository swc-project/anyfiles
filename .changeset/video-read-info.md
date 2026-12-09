---
video: minor
---

Read the container metadata and the stream metadata of video files without decoding media data: MP4, MOV, 3GP, WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS. The values follow FFmpeg (ffprobe), and `variableFrameRate` follows MediaInfo.

- Node.js: add `readVideoInfo`, `readVideoInfoSync`, `readVideoInfoFile`, `readVideoInfoFileSync`, `readVideoInfoStream`, and `readVideoInfoSource`. They read bytes, a file, a forward-only stream, a random-access source, or a `Blob`. The asynchronous functions take an `AbortSignal`. Also add `formatSupport`, `DEFAULT_MAX_HEADER_BYTES`, and `DEFAULT_PROBE_SIZE`.
- Python: add `read_video_info`, `read_video_info_file`, `read_video_info_stream`, and `read_video_info_source`. They read bytes, a file, a file object, or a `read` callable, and take a `timeout`. Also add `FORMAT_SUPPORT`, `DEFAULT_MAX_HEADER_BYTES`, `DEFAULT_PROBE_SIZE`, the `VideoError` exception classes, and the frozen result classes.
