# API reference

Each format family is one package for Node.js and one package for Python. The
two packages of a family have the same functions and options. Most Node.js
functions also have a synchronous form with the `Sync` suffix, and the image,
audio, and video families also have the constant `formatSupport`
(`FORMAT_SUPPORT` in Python).

| Family             | Node.js functions                                                                                                                                                                         | Python functions                                                                                                                                                                                      |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Image](./image)   | `detect`, `detectFile`, `detectStream`, `detectPrefixLenSync`, `supportedFormats`, `readImageInfo`, `readImageInfoFile`, `decode`, `decodeFile`, `encode`, `compareImages`, `ssim`, `resize`, `crop`, `alphaBounds`, `hashImage`, `hashDistanceSync`, `extractPalette`, `extractSwatches`, `selectSwatchesSync`, `applyPalette`, `quantize`, `nearestColorSync`, `remapPaletteSync` | `detect`, `detect_file`, `detect_stream`, `detect_prefix_len`, `supported_formats`, `read_image_info`, `read_image_info_file`, `decode`, `decode_file`, `encode`, `compare_images`, `ssim`, `resize`, `crop`, `alpha_bounds`, `hash_image`, `hash_distance`, `extract_palette`, `extract_swatches`, `select_swatches`, `apply_palette`, `quantize`, `nearest_color`, `remap_palette` |
| [Audio](./audio)   | `detect`, `detectFile`, `detectStream`, `detectPrefixLenSync`, `supportedFormats`, `readAudioInfo`, `readAudioInfoFile`                                                                       | `detect`, `detect_file`, `detect_stream`, `detect_prefix_len`, `supported_formats`, `read_audio_info`, `read_audio_info_file`                                                                         |
| [Video](./video)   | `detect`, `detectFile`, `detectStream`, `detectPrefixLenSync`, `supportedFormats`, `readVideoInfo`, `readVideoInfoFile`, `readVideoInfoStream`, `readVideoInfoSource` | `detect`, `detect_file`, `detect_stream`, `detect_prefix_len`, `supported_formats`, `read_video_info`, `read_video_info_file`, `read_video_info_stream`, `read_video_info_source` |
| [Font](./font) | Detection, `openFont`, `listFontFaces`, `readFontInfo`, `readFontCoverage`, `readFontGlyphs`, `convertFont`, `subsetFont` | Detection, `open_font`, `list_font_faces`, `read_font_info`, `read_font_coverage`, `read_font_glyphs`, `convert_font`, `subset_font` |
| [Archive](./archive) | `openArchive`, `scanArchive`, `createArchiveFile`, `extractArchive`, format detection | `open_archive`, `scan_archive`, `create_archive_file`, `extract_archive`, format detection |
| [PDF](./pdf)       | `isPdf`, `detectVersion`, `isPdfFile`, `detectVersionFile`, `isPdfStream`, `readPdfInfo`, `mergePdfs`, `selectPages`, `removePages`, `splitPdf`, `rotatePages`, `parsePageRanges`             | `is_pdf`, `detect_version`, `is_pdf_file`, `detect_version_file`, `is_pdf_stream`, `read_pdf_info`, `merge_pdfs`, `select_pages`, `remove_pages`, `split_pdf`, `rotate_pages`, `parse_page_ranges` |
| [Office](./office) | `detect`, `detectFile`, `detectStream`, `detectPrefixLenSync`, `supportedFormats`                                                                                                             | `detect`, `detect_file`, `detect_stream`, `detect_prefix_len`, `supported_formats`                                                                                                                    |

The `anyfiles` package detects the format of a file of any family. It is one
package for Node.js and one package for Python, like a family.

| Package                  | Node.js                                                                                      | Python                                                                             |
| ------------------------ | -------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| [Any format](./anyfiles) | `detect`, `detectFile`, `detectStream`, `detectPrefixLenSync`, `supportedFormats` (constant) | `detect`, `detect_file`, `detect_stream`, `detect_prefix_len`, `SUPPORTED_FORMATS` |

## Input

The functions take the bytes of a file: a `Uint8Array` in Node.js, for
example a `Buffer`, and `bytes` in Python. Some families also accept other
inputs; the image family, for example, accepts any object with the buffer
protocol in Python, and raw images in `encode`, `compareImages`, `ssim`,
`resize`, `crop`, `alphaBounds`, `hashImage`, and the palette functions.
The page functions of the PDF family also take an `ArrayBuffer` or a path
in Node.js, and any object with the buffer protocol or a path in Python. The
detection functions read only the leading bytes, so you can give them the
start of a file and not the whole file. The page of each family tells how
many bytes it needs. The functions that decode a file, for example `decode`
of the image family, need the whole file.

### File paths

The functions whose names end with `File` (Python: `_file`), for example
`detectFile` and `readImageInfoFile`, take the path of a file and read only
the byte ranges that they need. To get the format of a 2 GB video, they read
less than 1 KB and not the whole file. A function that decodes a file, for
example `decodeFile` of the image family, reads the whole file, but it
checks the format in the leading bytes first. The page functions of the
PDF family, for example `mergePdfs`, take a path in place of the bytes and
read the whole file. The path is a `string` or a `file:`
`URL` in Node.js, and a `str` or an `os.PathLike` object in Python.

- In Node.js, each file function has an asynchronous form, which reads the
  file on the libuv thread pool, and a form with the `Sync` suffix. An I/O
  error is an `Error` whose `code` is the Node.js errno name, for example
  `ENOENT`, `EACCES`, or `EISDIR`. Other I/O errors have the code `ERR_IO`.
- In Python, the file functions release the GIL while they read the file. An
  I/O error raises the `OSError` subclass of the error, for example
  `FileNotFoundError`.
- A format error is the same error as the error of the function that takes
  bytes.

### Streams

The functions whose names end with `Stream` (Python: `_stream`), for example
`detectStream`, read the leading bytes of a stream.

- In Node.js, the input is a web `ReadableStream` or an async iterable, for
  example a Node.js `Readable`. The function returns the result and a new
  `ReadableStream` that gives all of the bytes of the input, including the
  bytes that the function read.
- In Python, the input is a seekable binary file object. The function seeks
  back to the position before the call. For an object that cannot seek, read
  the prefix that `detect_prefix_len` asks for and call `detect`.

The video family also has `readVideoInfoStream` (Python:
`read_video_info_stream`), which reads the info of a whole video file from a
stream, and `readVideoInfoSource` (Python: `read_video_info_source`), which
reads it from a random-access source, for example an object in S3. In
Python, `read_video_info_stream` also accepts a file object that cannot
seek. See [`readVideoInfoStream`](./video#readvideoinfostream).

`detectPrefixLenSync` (Python: `detect_prefix_len`) tells how many leading bytes
`detect` needs for an input. The value can grow when more bytes are
available, for example for an audio file that starts with an ID3v2 tag.

## Names in each language

The Node.js API uses camel case, and the Python API uses snake case. A `null`
result in Node.js is `None` in Python.

In Node.js, a function name without the `Sync` suffix returns a promise and
does the work on the libuv thread pool, for example `detect`. The form with
the `Sync` suffix, for example `detectSync`, returns the result and blocks the
event loop. The Python functions return the result and have no suffix.
