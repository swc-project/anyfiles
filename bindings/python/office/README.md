# anyfiles-office

Office document processing for Python, written in Rust. `anyfiles-office`
identifies 8 office document formats from the leading bytes of a file: DOCX,
XLSX, PPTX, ODT, ODS, ODP, Compound File Binary (the container of legacy DOC,
XLS, and PPT files), and RTF.

For XLSX, inspect workbook metadata, scan rows or records in batches, or
edit a workbook and save a copy. The other formats support detection only.

## Install

```sh
pip install anyfiles-office
```

## Scan and edit an XLSX file

Use a scan to read rows without building an editable workbook. Sheet indexes
start at zero. Cell addresses start at one.

```python
from anyfiles_office import read_xlsx, scan_xlsx_sheets, write_xlsx_file

with scan_xlsx_sheets("book.xlsx", sheet=0, formulas="cached") as sheets:
    for sheet in sheets:
        for row in sheet.rows:
            print(row.index, row.values)

book = read_xlsx("book.xlsx")
book.sheet(0).set("A1", "Region")
write_xlsx_file("copy.xlsx", book)
```

`book.has_content_edits` flags edits that can make stored formula results
stale. The writer preserves formulas by default. It does not recalculate them.

For a large file, pass its path. Stream inputs must finish before scanning
starts. The default spool switches to disk above 4 MiB. Output streams buffer
the complete ZIP. See [XLSX processing](https://anyfiles.swc.rs/api/office#xlsx-processing).

## Detect the format of a file

```python
import anyfiles_office

anyfiles_office.detect_file("report.docx")
# => DetectedFormat(format='docx', mime_type='application/vnd.openxmlformats-officedocument.wordprocessingml.document')

anyfiles_office.supported_formats()
# => ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'cfb', 'rtf']
```

`detect_file` reads the prefix and can check the ZIP central directory.
When the format is not recognized, it returns `None`.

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
