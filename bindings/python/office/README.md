# anyformat-office

Office document detection for Python, written in Rust. `anyformat-office`
identifies 8 office document formats from the leading bytes of a file: DOCX,
XLSX, PPTX, ODT, ODS, ODP, Compound File Binary (the container of legacy DOC,
XLS, and PPT files), and RTF.

Today the package only identifies formats. More office document processing
will come later.

## Install

```sh
pip install anyformat-office
```

## Detect the format of a file

```python
import anyformat_office

anyformat_office.detect_file("report.docx")
# => DetectedFormat(format='docx', mime_type='application/vnd.openxmlformats-officedocument.wordprocessingml.document')

anyformat_office.supported_formats()
# => ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'cfb', 'rtf']
```

`detect_file` reads only the leading bytes of the file. When the format is not
recognized, it returns `None`.

## Documentation

- [Getting started](https://anyformat.swc.rs/guide/python/getting-started)
- [API reference](https://anyformat.swc.rs/api/office)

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
[`anyformat-pdf`](https://pypi.org/project/anyformat-pdf/).

## License

Apache-2.0.
