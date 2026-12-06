# anyformat-pdf

PDF detection for Python, written in Rust. `anyformat-pdf` checks if a file is
a PDF file and reads the PDF version from the file header.

Today the package only identifies PDF files. More PDF processing will come
later.

## Install

```sh
pip install anyformat-pdf
```

## Check a file

```python
import anyformat_pdf

anyformat_pdf.is_pdf_file("paper.pdf")
# => True

anyformat_pdf.detect_version_file("paper.pdf")
# => '1.7'
```

The functions read only the leading bytes of the file. When the file is not a
PDF file, `detect_version_file` returns `None`.

## Documentation

- [Getting started](https://anyformat.swc.rs/guide/python/getting-started)
- [API reference](https://anyformat.swc.rs/api/pdf)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyformat packages

anyformat processes the file formats of the web. To identify a file of any
family, use [`anyformat-core`](https://pypi.org/project/anyformat-core/). The
other families are [`anyformat-image`](https://pypi.org/project/anyformat-image/),
[`anyformat-audio`](https://pypi.org/project/anyformat-audio/),
[`anyformat-video`](https://pypi.org/project/anyformat-video/),
[`anyformat-font`](https://pypi.org/project/anyformat-font/), and
[`anyformat-office`](https://pypi.org/project/anyformat-office/).

## License

Apache-2.0.
