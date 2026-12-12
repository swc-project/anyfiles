import os
from typing import BinaryIO, Iterable, Literal, Mapping, Sequence, SupportsIndex, final, overload

# Any object that supports the buffer protocol: bytes, bytearray, memoryview,
# mmap, or an array, for example a NumPy array.
from typing_extensions import Buffer

def is_pdf(data: Buffer) -> bool:
    """Returns `True` when `data` starts with a PDF file header."""

def detect_version(data: Buffer) -> str | None:
    """Reads the version, for example `"1.7"`, from the PDF header of `data`.

    Returns `None` when the first 1024 bytes of `data` do not contain a PDF
    header.
    """

def is_pdf_file(path: str | os.PathLike[str]) -> bool:
    """Returns `True` when the file at `path` starts with a PDF file header.
    Reads only the first 1031 bytes.
    """

def detect_version_file(path: str | os.PathLike[str]) -> str | None:
    """Reads the version, for example `"1.7"`, from the PDF header of the file at
    `path`. Reads only the first 1031 bytes.

    Returns `None` when the first 1024 bytes of the file do not contain a PDF
    header.
    """

def is_pdf_stream(f: BinaryIO) -> bool:
    """Returns `True` when the seekable binary file object `f` starts with a PDF
    file header. Reads up to 1031 bytes from the position of `f`, and then
    seeks back to that position.
    """

HEADER_PREFIX_LEN: int
def detect_version_stream(f: BinaryIO) -> str | None: ...

class PdfError(ValueError):
    """The base class of the errors of the page functions. An argument error of one input of `merge_pdfs` (for example two passwords for one source) is a `PdfError` too, with `input`."""

    input: int | None
    """The index of the input in `merge_pdfs` that caused the error."""

# An item of a page selection. Annotate a mixed list as
# `list[PageSelectionItem]`, because a type checker infers `list[object]`.
PageSelectionItem = SupportsIndex | slice

class PdfParseError(PdfError):
    """The data is not a PDF file that the parser can read."""

class PdfPasswordError(PdfError):
    """The file is encrypted, and the password does not open it."""

class UnsupportedPdfError(PdfError):
    """The file uses a feature that the functions do not support, for example an unknown security handler."""

# A file path that cannot be read raises the built-in `OSError` subclass that
# `open()` raises (`FileNotFoundError`, `PermissionError`, ...), with
# `filename`. In `merge_pdfs` it also has the attribute `input`, the index of
# the input; read it with `getattr(e, "input", None)`, because the type of the
# built-in class does not declare it.

class PageIndexError(PdfError, IndexError):
    """A page index is not in the document."""

    page: int
    """The page index as the caller gave it, not normalized
    (`select_pages(data, -20)` on 15 pages gives -20). From
    `parse_page_ranges`, the index that the text gives (`"r20"` gives -20),
    so `page + page_count + 1` is the qpdf page number."""
    page_count: int
    """The number of pages of the document."""

# A PDF file: an object with the buffer protocol (bytes, bytearray,
# memoryview, mmap), or the path of a file. A `str` is a path. A file object
# is not accepted: pass `f.read()`, or `bio.getbuffer()` for `io.BytesIO`.
# A `str` that starts with `%PDF`, `JVBER`, `data:`, `http://`, or `https://`
# raises `ValueError` with a hint for each prefix, as in Node.js:
# `base64.b64decode(text)`, `base64.b64decode(text.partition(",")[2])` for a
# data URI, and `urllib.request.urlopen(url).read()`. A `Path`, or `./` in
# front, passes such a path. An object with a `read` method raises
# `TypeError` with the hint "pass f.read(), or bio.getbuffer() for
# io.BytesIO". In `merge_pdfs`, the `ValueError` of a prefix is a `PdfError`
# with `input`, and the `TypeError` has an `input` attribute. Errors that
# `PdfPart()` raises have no `input`: the part is not in a list yet.
# At run time, `Buffer` is `collections.abc.Buffer` on Python 3.12 and later,
# and `bytes | bytearray | memoryview` on Python 3.10 and 3.11.
PdfSource = Buffer | str | os.PathLike[str]

# A 0-based page index (negative counts from the end), a slice, or an
# iterable of them (a list, a range, a generator, a NumPy array). A page can
# occur more than once. A `tuple` raises `TypeError` at run time, because
# pypdf reads `(start, end)` as a range; type checkers cannot see this rule.
PageSelection = SupportsIndex | slice | Iterable[SupportsIndex | slice]

# A `str` is encoded as the security handler requires. `bytes` are used as is.
PdfPassword = str | bytes

@overload
def parse_page_ranges(text: str, *, page_count: SupportsIndex) -> list[int]: ...
@overload
def parse_page_ranges(text: str, *, page_count: None = None) -> list[int | slice]:
    """Parses a page selection that a person typed, with 1-based page numbers,
    for example `"1-3, 5, 8-"`, to a 0-based selection:
    `[slice(0, 3), 4, slice(7, None)]`.

    With `page_count`, also accepts the items that need the page count, and
    raises `PageIndexError` for a page number larger than `page_count`.
    Raises `ValueError` for a text that is not valid, and for an item that
    needs `page_count` when it is not given."""

@final
class PdfPart:
    """The pages of one input of `merge_pdfs`."""

    def __init__(
        self,
        data: PdfSource,
        *,
        pages: PageSelection | None = None,
        rotate: SupportsIndex | None = 0,
        rotate_mode: Literal["add", "set"] | None = "add",
        password: PdfPassword | None = None,
        outline: str | None = None,
        outlines: bool | None = None,
        separate: bool | None = False,
    ) -> None:
        """Checks the types, the tuple rule, and the multiple of 90 here, and
        raises `TypeError` or `ValueError` here. Converts `pages` to a list,
        so a generator is read once."""
    @property
    def data(self) -> PdfSource:
        """The object that was given, not a copy."""
    @property
    def pages(self) -> list[int | slice] | None: ...
    @property
    def rotate(self) -> int: ...
    @property
    def rotate_mode(self) -> Literal["add", "set"]: ...
    @property
    def password(self) -> PdfPassword | None: ...
    @property
    def outline(self) -> str | None: ...
    @property
    def outlines(self) -> bool | None:
        """A value set here overrides the `outlines` option. For the base
        document, only the value of `inputs[base]` counts: False removes the
        base document's outline; on the other parts of the base document it
        has no effect."""
    @property
    def separate(self) -> bool: ...

# PdfRect, PdfPageInfo, and PdfInfo are frozen and compare by value, with a
# hash and a repr, as `Rect` of anyfiles_image. They are not iterable.

@final
class PdfRect:
    """A rectangle in PDF user space. `x` and `y` are the lower-left corner."""

    @property
    def x(self) -> float: ...
    @property
    def y(self) -> float: ...
    @property
    def width(self) -> float: ...
    @property
    def height(self) -> float: ...

@final
class PdfPageInfo:
    """The boxes and the rotation of a page."""

    @property
    def width(self) -> float:
        """The width as a viewer shows it, in points: the crop box width, or
        its height when `rotation` is 90 or 270, times `user_unit`. It is not
        the media box width."""
    @property
    def height(self) -> float:
        """The height of the page as a viewer shows it, in points. See `width`."""
    @property
    def rotation(self) -> Literal[0, 90, 180, 270]:
        """The clockwise rotation of the page: 0, 90, 180, or 270."""
    @property
    def media_box(self) -> PdfRect:
        """The media box."""
    @property
    def crop_box(self) -> PdfRect:
        """The crop box intersected with the media box. Default: the media box."""
    @property
    def bleed_box(self) -> PdfRect:
        """The bleed box intersected with the media box. Default: the crop box."""
    @property
    def trim_box(self) -> PdfRect:
        """The trim box intersected with the media box. Default: the crop box."""
    @property
    def art_box(self) -> PdfRect:
        """The art box intersected with the media box. Default: the crop box."""
    @property
    def user_unit(self) -> float:
        """The size of a user space unit in points. Default: 1."""
    @property
    def defined_boxes(self) -> frozenset[Literal["media", "crop", "bleed", "trim", "art"]]:
        """The boxes that the page, or a `/Pages` node above it, defines with
        a valid value. A box that is not in the set has its default value."""

@final
class PdfInfo:
    """The result of `read_pdf_info`."""

    @property
    def version(self) -> str:
        """The version of the PDF header, for example "1.7"."""
    @property
    def page_count(self) -> int:
        """The number of pages: `len(pages)`."""
    @property
    def encrypted(self) -> bool:
        """True when the file has an encryption dictionary, also when the
        empty password opens it."""
    @property
    def repaired(self) -> bool:
        """True when the parser had to reconstruct the cross-reference table."""
    @property
    def pages(self) -> list[PdfPageInfo]:
        """One item for each page, from a walk of the page tree.
        `len(pages) == page_count`. Each access returns a new list of the same
        objects."""

class PdfSummary:
    """Document properties and the page count without per-page geometry. Dates are PDF text."""

    @property
    def version(self) -> str: ...
    @property
    def page_count(self) -> int: ...
    @property
    def encrypted(self) -> bool: ...
    @property
    def repaired(self) -> bool: ...
    @property
    def title(self) -> str | None: ...
    @property
    def author(self) -> str | None: ...
    @property
    def subject(self) -> str | None: ...
    @property
    def keywords(self) -> str | None: ...
    @property
    def creator(self) -> str | None: ...
    @property
    def producer(self) -> str | None: ...
    @property
    def creation_date(self) -> str | None: ...
    @property
    def mod_date(self) -> str | None: ...

def read_pdf_summary(data: PdfSource, *, password: PdfPassword | None = None) -> PdfSummary: ...

def read_pdf_info(data: PdfSource, *, password: PdfPassword | None = None) -> PdfInfo:
    """Reads the version, the page count, and the boxes and rotations of the
    pages. Raises `PdfPasswordError` when the password, or the empty
    password, does not open the file."""

def merge_pdfs(
    inputs: Iterable[PdfSource | PdfPart],
    *,
    base: SupportsIndex | None = None,
    outlines: bool | None = True,
    page_labels: bool | None = True,
    form_fields: Literal["rename", "join"] | None = "rename",
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes:
    """Copies the pages of the inputs, in order, to a new PDF file.

    `inputs` must be an iterable of sources or parts: a single `str`,
    `bytes`, buffer, or `os.PathLike` raises `TypeError`."""

def select_pages(
    data: PdfSource,
    pages: PageSelection,
    *,
    password: PdfPassword | None = None,
    outlines: bool | None = True,
    page_labels: bool | None = True,
    form_fields: Literal["rename", "join"] | None = "rename",
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes:
    """Makes a copy of the document with only the selected pages, in the order
    of the zero-based selection. Use a list or generator, not a tuple. The output keeps all document-level data."""

def select_page_ranges(
    data: PdfSource,
    text: str,
    *,
    password: PdfPassword | None = None,
    outlines: bool | None = True,
    page_labels: bool | None = True,
    form_fields: Literal["rename", "join"] | None = "rename",
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes:
    """Select pages from one-based range text, for example "1,3-z"."""

def remove_pages(
    data: PdfSource,
    pages: PageSelection,
    *,
    password: PdfPassword | None = None,
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes:
    """Removes the selected pages. The other pages keep their order and their
    page labels. The output keeps all document-level data."""

def split_pdf(
    data: PdfSource,
    *,
    ranges: Iterable[PageSelection] | None = None,
    every: SupportsIndex | None = None,
    password: PdfPassword | None = None,
    document_data: bool | None = False,
    outlines: bool | None = True,
    page_labels: bool | None = True,
    form_fields: Literal["rename", "join"] | None = "rename",
    object_streams: bool | None = None,
    version: str | None = None,
) -> list[bytes]:
    """Splits a PDF file into new PDF files: one file for each selection of
    `ranges`, one file for each `every` pages, or by default one file for
    each page."""

@overload
def rotate_pages(
    data: PdfSource,
    angles: SupportsIndex,
    *,
    pages: PageSelection | None = None,
    mode: Literal["add", "set"] | None = "add",
    password: PdfPassword | None = None,
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes: ...
@overload
def rotate_pages(
    data: PdfSource,
    angles: Mapping[int, SupportsIndex] | Sequence[SupportsIndex | None],
    *,
    pages: None = None,
    mode: Literal["add", "set"] | None = "add",
    password: PdfPassword | None = None,
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes:
    """Rotates pages clockwise: by one angle the pages of `pages`, each page
    of a mapping from page index to angle, or page `i` by item `i` of a
    sequence (`None` leaves a page unchanged). Each angle is a multiple of
    90. Changes only the rotation attribute of the pages."""
