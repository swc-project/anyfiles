# API reference

Each family has a Node.js package and a Python package. Use the
[anyfiles detector](./anyfiles) when the family is unknown. To check whether
an installed package can process the detected format, pass the module and
format ID to `formatCapabilitiesSync` or `format_capabilities`. For example,
GIF supports metadata reads but not pixel decoding.

| Reference | What it covers |
| --- | --- |
| [Any format](./anyfiles) | Detect uploads, replay streams, and check processing support. |
| [Image](./image) | Detect formats, read metadata, decode and encode, compare and transform images, compute hashes, and work with palettes. |
| [Audio](./audio) | Read stream properties, tags, and individual pictures. |
| [Video](./video) | Identify video formats and read MP4, MOV, and 3GP track headers. |
| [Font](./font) | Detect formats, inspect faces and glyphs, plan coverage, convert containers, and subset fonts. |
| [Archive](./archive) | Look up members, read byte ranges, create archives, and report extraction results. |
| [PDF](./pdf) | Detect PDFs, read metadata, and select, merge, split, or rotate pages. |
| [Office](./office) | Detect Office formats and read, edit, scan, and write XLSX workbooks. |

## Input

For byte detection, pass a `Uint8Array` (including a Node.js `Buffer`) or a
Python buffer such as `bytes`, `bytearray`, or `memoryview`. In Python
signatures, `Buffer` means an object that supports the buffer protocol.
In Node.js, the asynchronous byte detector rejects invalid input with `TypeError`
(`ERR_INVALID_ARG_TYPE`); the synchronous detector throws it. The cross-family
`detect` also accepts a Node.js `Blob` or `File` and reads it in full.

A prefix often suffices for detection. For a ZIP-based Office document, a
data descriptor can stop the local header scan. Supply the complete bytes or
a path so the detector can check the ZIP central directory. Detection does
not validate the file. Decoders need the complete input.

Some operations accept more input types. For example, the image package can
resize raw pixels, and PDF page operations accept paths as well as bytes.
See the family reference for the types that each function accepts.

### File paths

The functions whose names end with `File` (Python: `_file`), for example
`detectFile` and `readImageInfoFile`, take the path of a file and read only
the byte ranges that they need. For example, `readVideoInfoFile` seeks to
the movie headers even when they follow the media data. A decoder such as
`decodeFile` of the image family reads the whole file, but it
checks the format in the leading bytes first. The page functions of the
PDF family, for example `mergePdfs`, take a path in place of the bytes and
read the whole file. The path is a `string` or a `file:`
`URL` in Node.js, and a `str` or an `os.PathLike` object in Python.

- In Node.js, many file functions have an asynchronous form, which reads the
  file on the libuv thread pool, and a form with the `Sync` suffix. An I/O
  error is an `Error` whose `code` is the Node.js errno name, for example
  `ENOENT`, `EACCES`, or `EISDIR`. Other I/O errors have the code `ERR_IO`.
- In Python, the file functions release the GIL while they read the file. An
  I/O error raises the `OSError` subclass of the error, for example
  `FileNotFoundError`.
- A format error is the same error as the error of the function that takes
  bytes.

### Streams

For **Node.js** stream detection, pass a Web `ReadableStream` or an async
iterable of `Uint8Array` chunks to `detectStream`. Read the returned `stream`
instead of the input. It replays all bytes, including the detection prefix.

- The default mode checks only the requested prefix, even if the last chunk
  contains more bytes. `complete` means the detector observed the end of the
  input, not that it recognized or validated the file.
- To include the ZIP directory, use `{ mode: 'complete', maxInputBytes: 16777216 }`.
  This buffers the entire input and rejects with `ERR_OUT_OF_RANGE` above
  the specified limit (16 MiB here). Both modes return `{ result, stream, complete }`.

For **Python**, `detect_stream` normally requires a seekable binary file and
restores its position. For a blocking reader that cannot seek, use the
[cross-family detector](./anyfiles#detectstream) with `replay=True`.
Read from the returned `.stream`. This mode checks only the prefix. The
individual family packages do not take the `replay` option.

`detectPrefixLenSync` (Python: `detect_prefix_len`) tells how many leading bytes
`detect` needs for an input. The value can grow when more bytes are
available, for example for an audio file that starts with an ID3v2 tag.

## Names in each language

The Node.js API uses camel case, and the Python API uses snake case. A `null`
result in Node.js is `None` in Python.

In Node.js, `await detect(data)` returns the result asynchronously.
`detectSync(data)` runs on the calling thread. Not every function has both
forms. For example, `detectStream` is asynchronous and `supportedFormats()`
in a family package returns an array directly. Python functions return the
result without a `Sync` suffix.
