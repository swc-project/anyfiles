---
anyfiles: patch
audio: patch
---

Detect MP3 files with an ID3v2 tag larger than 16 MiB in the audio functions `detect` (asynchronous), `detectFile`, and `detectFileSync` in Node.js and `detect_file` and `detect_stream` in Python, and in the `anyfiles` functions `detectFile` (Node.js) and `detect_file` (Python). The Node.js `detectStream` functions and the other `anyfiles` stream and asynchronous buffer functions do not change.
