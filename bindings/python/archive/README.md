# anyfiles-archive

Archive processing and compression format detection for Python, written in Rust.
`anyfiles-archive` identifies 9 archive and compression formats from the
leading bytes of a file: ZIP, tar, gzip, bzip2, XZ, Zstandard, LZ4, 7z, and
RAR. A ZIP-based office document, for example a DOCX file, is not a ZIP
archive for this package. Use
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/) to identify it.

Use `open_archive` to list and read ZIP, tar, and tar.gz members. Use
`extract_archive` to unpack them into a directory you control and
`create_archive_file` to publish a new archive.

## Install

```sh
pip install anyfiles-archive
```

## Look up and extract members

```python
from anyfiles_archive import ExtractionReport, open_archive

with open_archive("release.zip") as archive:
    if archive.has("package.json"):
        entry = archive.entry("package.json")
        print(entry.index, entry.size)
    report = ExtractionReport()
    try:
        archive.extract("staging", report=report, if_exists="skip")
    finally:
        print(report.written, report.skipped, report.failed, report.bytes_written)
```

A name selects the last matching member. Use `find_all(name)` for every match
or `iter_entries()` to visit the index one entry at a time. The report lists
zero-based indexes. An extraction error stops the operation.

## Create an archive

```python
from anyfiles_archive import WriteEntry, create_archive_file

create_archive_file("release.zip", [WriteEntry("version.txt", data=b"1.0")],
                    format="zip", reproducible=True, exclusive=True)
```

`exclusive=True` prevents the file writer from replacing an existing file.

## Detect the format of a file

```python
import anyfiles_archive

anyfiles_archive.detect_file("release.tar.gz")
# => DetectedFormat(format='gzip', mime_type='application/gzip')

anyfiles_archive.supported_formats()
# => ['zip', 'tar', 'gzip', 'bzip2', 'xz', 'zstd', 'lz4', '7z', 'rar']
```

`detect_file` reads the prefix and can check the ZIP central directory.
It returns `None` for an unknown format or a ZIP-based Office document.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/archive)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyfiles packages

anyfiles processes the file formats of the web. To identify a file of any
family, use [`anyfiles`](https://pypi.org/project/anyfiles/). The
other families are [`anyfiles-image`](https://pypi.org/project/anyfiles-image/),
[`anyfiles-audio`](https://pypi.org/project/anyfiles-audio/),
[`anyfiles-video`](https://pypi.org/project/anyfiles-video/),
[`anyfiles-font`](https://pypi.org/project/anyfiles-font/),
[`anyfiles-pdf`](https://pypi.org/project/anyfiles-pdf/), and
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/).

## License

Apache-2.0.
