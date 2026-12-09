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

The 0.3.0 metadata reader included code and tables from FFmpeg. If you have
a copy of 0.3.0, see the [licensing correction and installation instructions
for format detection](https://anyfiles.swc.rs/api/video#licensing-correction-for-video-030).
