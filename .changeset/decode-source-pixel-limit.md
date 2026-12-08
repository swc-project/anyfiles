---
image: patch
---

`decodeFile` reads the headers of a PNG or JPEG file before the rest of the file. When the image has more pixels than `maxPixels`, it fails with `ERR_IMAGE_LIMIT` and does not read the whole file into memory.
