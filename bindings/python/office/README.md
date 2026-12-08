# anyfiles-office

Office document detection for Python, written in Rust. `anyfiles-office`
identifies 8 office document formats from the leading bytes of a file: DOCX,
XLSX, PPTX, ODT, ODS, ODP, Compound File Binary (the container of legacy DOC,
XLS, and PPT files), and RTF.

Today the package only identifies formats. More office document processing
will come later.

## Install

```sh
pip install anyfiles-office
```

## Detect the format of a file

```python
import anyfiles_office

anyfiles_office.detect_file("report.docx")
# => DetectedFormat(format='docx', mime_type='application/vnd.openxmlformats-officedocument.wordprocessingml.document')

anyfiles_office.supported_formats()
# => ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'cfb', 'rtf']
```

`detect_file` reads only the leading bytes of the file. When the format is not
recognized, it returns `None`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/office)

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
[`anyfiles-archive`](https://pypi.org/project/anyfiles-archive/), and
[`anyfiles-pdf`](https://pypi.org/project/anyfiles-pdf/).

## License

Apache-2.0.
