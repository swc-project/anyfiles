from typing import final

@final
class DetectedFormat:
    """A format identified by `detect`."""

    @property
    def format(self) -> str:
        """The stable lowercase identifier of the format, for example `"docx"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

def detect(data: bytes) -> DetectedFormat | None:
    """Identifies the office document format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """

def supported_formats() -> list[str]:
    """Returns the identifiers of every format that `detect` can return."""
