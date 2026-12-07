import os
from typing import BinaryIO, Final, Literal, Sequence, final

# Any object that supports the buffer protocol: bytes, bytearray, memoryview,
# or an array, for example a NumPy array.
from typing_extensions import Buffer

AudioFormat = Literal[
    "mp3", "aac", "m4a", "flac", "wav", "aiff", "opus", "ogg", "midi", "amr"
]
AudioCodec = Literal[
    "mp2",
    "mp3",
    "aac",
    "alac",
    "flac",
    "vorbis",
    "opus",
    "speex",
    "pcm",
    "pcm-float",
    "alaw",
    "ulaw",
]
TagKey = Literal[
    "title",
    "artist",
    "album",
    "album-artist",
    "track-number",
    "track-total",
    "disc-number",
    "disc-total",
    "date",
    "genre",
    "composer",
    "comment",
    "lyrics",
    "compilation",
    "bpm",
    "isrc",
    "copyright",
    "publisher",
    "encoder",
]
PictureType = Literal[
    "other",
    "file-icon",
    "other-file-icon",
    "front-cover",
    "back-cover",
    "leaflet",
    "media",
    "lead-artist",
    "artist",
    "conductor",
    "band",
    "composer",
    "lyricist",
    "recording-location",
    "during-recording",
    "during-performance",
    "screen-capture",
    "bright-colored-fish",
    "illustration",
    "band-logo",
    "publisher-logo",
]
TagBlockKind = Literal[
    "id3v2", "id3v1", "ape", "vorbis-comment", "mp4-ilst", "riff-info", "aiff-text"
]

class UnsupportedFormatError(ValueError):
    """The format is unknown, has no implementation of the operation, or is not allowed."""

    format: AudioFormat | None

class AudioDecodeError(ValueError):
    """The data is not a valid file of its format."""

    format: AudioFormat | None

class AudioLimitError(ValueError):
    """A tag or a picture is larger than `max_tag_bytes` allows."""

    format: AudioFormat | None

@final
class DetectedFormat:
    """A format identified by `detect`."""

    @property
    def format(self) -> str:
        """The stable lowercase identifier of the format, for example `"mp3"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

def detect(data: bytes) -> DetectedFormat | None:
    """Identifies the audio format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """

def detect_prefix_len(data: bytes) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """

def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the audio format of the file at `path`. Reads only the leading
    bytes that `detect_prefix_len` asks for.

    Returns `None` when the format is not recognized.
    """

def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the audio format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """

def supported_formats() -> list[str]:
    """Returns the identifiers of every format that `detect` can return."""

@final
class FormatSupport:
    """The operations that are available for a format."""

    @property
    def format(self) -> AudioFormat:
        """The format."""

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""

    @property
    def read_info(self) -> bool:
        """`read_audio_info` can read files of the format."""

    @property
    def write_tags(self) -> bool:
        """The tags of files of the format can be written. False for every format today."""

FORMAT_SUPPORT: Final[tuple[FormatSupport, ...]]
"""The operations that are available for each format that `detect` identifies."""

DEFAULT_MAX_TAG_BYTES: Final[int]
"""The default value of `max_tag_bytes`: 67108864 (64 MiB)."""

@final
class CommonTags:
    """The first value of each common tag. A tag that the file does not have is None."""

    @property
    def title(self) -> str | None: ...
    @property
    def artist(self) -> str | None: ...
    @property
    def album(self) -> str | None: ...
    @property
    def album_artist(self) -> str | None: ...
    @property
    def track_number(self) -> int | None: ...
    @property
    def track_total(self) -> int | None: ...
    @property
    def disc_number(self) -> int | None: ...
    @property
    def disc_total(self) -> int | None: ...
    @property
    def date(self) -> str | None:
        """The release date, as the file stores it, for example "2024" or "2024-05-01"."""

    @property
    def year(self) -> int | None:
        """The first four digits of `date`."""

    @property
    def genre(self) -> str | None: ...
    @property
    def composer(self) -> str | None: ...
    @property
    def comment(self) -> str | None: ...
    @property
    def lyrics(self) -> str | None: ...
    @property
    def compilation(self) -> bool | None: ...
    @property
    def bpm(self) -> float | None: ...
    @property
    def isrc(self) -> str | None: ...
    @property
    def copyright(self) -> str | None: ...
    @property
    def publisher(self) -> str | None: ...
    @property
    def encoder(self) -> str | None: ...

@final
class Picture:
    """A picture in a tag, for example the front cover."""

    @property
    def picture_type(self) -> PictureType:
        """The type of the picture, for example "front-cover"."""

    @property
    def mime_type(self) -> str:
        """The MIME type. When the tag does not give it, the detected MIME type or ""."""

    @property
    def description(self) -> str:
        """The description of the picture. Often empty."""

    @property
    def size(self) -> int:
        """The size of the picture data in bytes."""

    @property
    def data(self) -> bytes | None:
        """The picture data when `pictures` is "data". Otherwise None."""

@final
class TagEntry:
    """A text entry of a tag block, with the key that the format uses, for example "TIT2" or "©nam"."""

    @property
    def key(self) -> str: ...
    @property
    def values(self) -> list[str]: ...

@final
class TagBlock:
    """A tag block of the file, with its text entries in the order of the file."""

    @property
    def kind(self) -> TagBlockKind:
        """The kind of the block, for example "id3v2"."""

    @property
    def version(self) -> str | None:
        """The version of the tag format, for example "2.4" for ID3v2.4."""

    @property
    def entries(self) -> list[TagEntry]: ...

class AudioInfo:
    """The properties of the audio stream and the tags of an audio file."""

    @property
    def format(self) -> AudioFormat:
        """The format of the file."""

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""

    @property
    def codec(self) -> AudioCodec | None:
        """The codec of the audio stream, for example "aac"."""

    @property
    def duration(self) -> float | None:
        """The duration in seconds."""

    @property
    def duration_exact(self) -> bool:
        """True when the file stores the duration. False when it is an estimate from the bitrate."""

    @property
    def sample_frames(self) -> int | None:
        """The number of samples in each channel. None when `duration_exact` is False,
        and for a chained Ogg file whose streams have different sample rates."""

    @property
    def sample_rate(self) -> int | None:
        """The sample rate in Hz."""

    @property
    def channels(self) -> int | None:
        """The number of channels."""

    @property
    def bits_per_sample(self) -> int | None:
        """The number of bits of each sample, for a lossless codec."""

    @property
    def bitrate(self) -> int | None:
        """The average bitrate in bits per second."""

    @property
    def common(self) -> CommonTags:
        """The first value of each common tag."""

    @property
    def tags(self) -> dict[TagKey, list[str]]:
        """The normalized tags of every tag block: each key that the file has,
        with all of its values in the order of the file. Each access returns a
        new dict.
        """

    @property
    def pictures(self) -> list[Picture]:
        """The pictures of every tag block, in the order of the file."""

    @property
    def tag_blocks(self) -> list[TagBlock]:
        """The tag blocks, in the order of the file."""

@final
class Mp3Info(AudioInfo):
    """The info of an MP3 file."""

    @property
    def mpeg_version(self) -> Literal["1", "2", "2.5"]:
        """The MPEG version."""

    @property
    def layer(self) -> int:
        """The layer: 1, 2, or 3."""

    @property
    def channel_mode(
        self,
    ) -> Literal["stereo", "joint-stereo", "dual-channel", "mono"]:
        """The channel mode."""

    @property
    def vbr_header(self) -> Literal["xing", "info", "vbri"] | None:
        """The header in the first frame that stores the number of frames."""

    @property
    def encoder(self) -> str | None:
        """The encoder in the LAME tag, for example "LAME3.100"."""

@final
class FlacInfo(AudioInfo):
    """The info of a FLAC file."""

    @property
    def md5(self) -> str | None:
        """The MD5 hash of the decoded audio in hexadecimal, or None when the
        encoder did not compute it."""

def read_audio_info(
    data: Buffer,
    *,
    formats: Sequence[AudioFormat] | None = None,
    tags: bool | None = True,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = 67108864,
) -> AudioInfo:
    """Reads the properties of the audio stream and the tags of an audio file.
    Detects the format with `detect`. Does not decode the audio. When `detect`
    finds no format, also reads an MP3 file with other data between the ID3v2
    tag and the first frame, and an MPEG-4 file with another brand, for
    example `isom`, that has a sound track and no video track.

    A tag that is not valid does not make the function fail: the result keeps
    the entries before the problem. A stream header that is not valid raises
    `AudioDecodeError`.

    `pictures`: "none" skips pictures, "info" reads the type, the MIME type,
    the description, and the size of each picture, and "data" also reads the
    data. `duration`: how to find a duration that the file does not store.
    "fast" estimates it from the bitrate, and "exact" counts the frames of the
    whole file. Only MP3 files without a Xing or VBRI header need this.
    `max_tag_bytes`: the maximum size of a tag block or a picture that the
    function reads into memory. A larger one raises `AudioLimitError`. None
    selects the default value of each option.
    """

def read_audio_info_file(
    path: str | os.PathLike[str],
    *,
    formats: Sequence[AudioFormat] | None = None,
    tags: bool | None = True,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = 67108864,
) -> AudioInfo:
    """Reads the properties of the audio stream and the tags of the audio file
    at `path`, as `read_audio_info` does. Reads only the byte ranges that it
    needs: the headers, the tags, and for Ogg files the last page.
    """

__all__ = [
    "DEFAULT_MAX_TAG_BYTES",
    "FORMAT_SUPPORT",
    "AudioDecodeError",
    "AudioInfo",
    "AudioLimitError",
    "CommonTags",
    "DetectedFormat",
    "FlacInfo",
    "FormatSupport",
    "Mp3Info",
    "Picture",
    "TagBlock",
    "TagEntry",
    "UnsupportedFormatError",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "read_audio_info",
    "read_audio_info_file",
    "supported_formats",
]
