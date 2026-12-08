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

Fix the stream functions of the Node.js packages, for example `detectStream`, when the input reuses the memory of a `Buffer` for the next chunk. The returned stream now has the bytes of each chunk as the input gave them.
