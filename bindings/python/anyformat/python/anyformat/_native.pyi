from typing import Final, Literal, Sequence, final

# Any object that supports the buffer protocol: bytes, bytearray, memoryview,
# or an array, for example a NumPy array.
from typing_extensions import Buffer

Family = Literal["image", "audio", "video", "font", "pdf", "office"]

@final
class DetectedFile:
    """A file format identified by `detect`, with its family."""

    @property
    def family(self) -> Family:
        """The family of the format, for example `"image"`."""

    @property
    def format(self) -> str:
        """The identifier of the format in its family, for example `"png"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

    @property
    def extensions(self) -> tuple[str, ...]:
        """The usual file extensions of the format, without a dot. The first
        extension is the most common one."""

def detect(data: Buffer, *, families: Sequence[Family] | None = None) -> DetectedFile | None:
    """Identifies the format of `data` from its leading bytes. Tries the
    families in the order image, video, audio, font, pdf, office, and returns
    the first match.

    `families` limits the detection to these families. Returns `None` when
    the format is not recognized.
    """

SUPPORTED_FORMATS: Final[tuple[DetectedFile, ...]]
"""Every format that `detect` can return, grouped by family in the order that
`detect` tries the families."""
