---
image: minor
---

Python: the image functions accept NumPy `uint8` arrays of pixels with the shape `(height, width)`, `(height, width, 3)`, or `(height, width, 4)`, and `numpy.asarray` converts `RawImage`, `IndexedImage`, and `ImageHash` to arrays. Add `RawImage.from_array` and `ImageHash.from_array`. An array with 2 or more dimensions is now an image, not an encoded file, so the palette functions no longer raise `ImageDecodeError` for it.
