---
video: major
---

Remove the video metadata reader: `readVideoInfo`, `readVideoInfoSync`,
`readVideoInfoFile`, `readVideoInfoFileSync`, `readVideoInfoStream`,
`readVideoInfoSource`, `formatSupport`, `DEFAULT_MAX_HEADER_BYTES`, and
`DEFAULT_PROBE_SIZE` in Node.js, and `read_video_info`,
`read_video_info_file`, `read_video_info_stream`, `read_video_info_source`,
`FORMAT_SUPPORT`, and the result and error classes in Python. The package
now only detects video formats.
