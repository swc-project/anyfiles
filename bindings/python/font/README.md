# anyfiles-font

Font processing and detection for Python, written in Rust. `anyfiles-font` identifies
6 font formats from the leading bytes of a file: TrueType and OpenType (TTF and
OTF), font collections (TTC), WOFF, WOFF2, and Embedded OpenType (EOT).

Inspect font metadata and Unicode coverage, extract collection faces, and build
SFNT, WOFF, and WOFF2 subsets.

## Install

```sh
pip install anyfiles-font
```

## Make a web font subset

Check that the license for `source.ttf` permits subsetting and web distribution.
See [Check embedding permissions](https://anyfiles.swc.rs/api/font/processing#check-embedding-permissions).

```python
from pathlib import Path
from anyfiles_font import open_font, plan_font_coverage, subset_font

font = open_font("source.ttf")
plan = plan_font_coverage(font, text="한글")
if plan.unicode_range:
    data = subset_font(font, ranges=plan.ranges, format="woff2", woff2_quality=8)
    Path("korean.woff2").write_bytes(data)
```

Use `plan.unicode_range` for CSS and pass `plan.fallback_text` to the next
font. Coverage checks character mappings, not shaping. WOFF2 quality ranges
from 0 to 11 and defaults to 8. Higher levels favor smaller files.

## Detect the format of a file

```python
import anyfiles_font

anyfiles_font.detect_file("Inter.woff2")
# => DetectedFormat(format='woff2', mime_type='font/woff2')

anyfiles_font.supported_formats()
# => ['ttf', 'otf', 'ttc', 'woff', 'woff2', 'eot']
```

`detect_file` reads only the leading bytes of the file. When the format is not
recognized, it returns `None`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/font)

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
[`anyfiles-archive`](https://pypi.org/project/anyfiles-archive/),
[`anyfiles-pdf`](https://pypi.org/project/anyfiles-pdf/), and
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/).

## License

Apache-2.0.
