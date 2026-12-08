---
anyfiles: patch
audio: patch
font: patch
image: patch
office: patch
pdf: patch
video: patch
---

Make the native modules smaller: the allocator no longer copies the size checks of mimalloc into each allocation and each free.
