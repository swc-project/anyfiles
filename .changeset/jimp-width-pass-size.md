---
image: patch
---

Return an image error when the intermediate buffer of a Jimp resize does not fit in memory on a 32-bit target, instead of panicking or returning wrong pixels.
