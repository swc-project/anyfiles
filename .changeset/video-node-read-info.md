---
video: minor
---

Add `readVideoInfo`, `readVideoInfoSync`, `readVideoInfoFile`, `readVideoInfoFileSync`, `readVideoInfoStream`, and `readVideoInfoSource` to `@swc/anyfiles-video`. They read the container metadata and the stream metadata of a video file from bytes, a file, a forward-only stream, a random-access source, or a `Blob`, without decoding media data. The asynchronous functions take an `AbortSignal`. Also add `formatSupport`, `DEFAULT_MAX_HEADER_BYTES`, and `DEFAULT_PROBE_SIZE`.
