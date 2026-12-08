---
utils: patch
anyfiles: patch
audio: patch
font: patch
image: patch
office: patch
pdf: patch
video: patch
---

Release the lock on an input `ReadableStream` when the stream returned by a Node.js stream function, for example `detectStream`, ends or is canceled, so that the caller can use or cancel the input again.
