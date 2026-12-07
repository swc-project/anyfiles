"""High-performance audio processing.

This module is the public API of the anyfiles-audio package. The native
extension module `anyfiles_audio._native` implements the processing
operations. Optional feature packages will connect to the public API here.
"""

from __future__ import annotations

import io
import os
from typing import Any, BinaryIO, Literal, Sequence

from ._native import invoke as _invoke

_OP_DETECT = 0
_OP_DETECT_PREFIX_LEN = 1
_OP_DETECT_FILE = 2
_OP_FORMAT_SUPPORT = 3
_OP_READ_AUDIO_INFO = 4
_OP_READ_AUDIO_INFO_FILE = 5

DEFAULT_MAX_TAG_BYTES = 64 * 1024 * 1024
_MAX_U64 = (1 << 64) - 1

_NEW = object.__new__
_SETATTR = object.__setattr__

_PICTURE_MODES = ("none", "info", "data")
_DURATION_MODES = ("fast", "exact")
_PICTURE_MODE_INDEX = {name: i for i, name in enumerate(_PICTURE_MODES)}
_DURATION_MODE_INDEX = {name: i for i, name in enumerate(_DURATION_MODES)}


# ---------------------------------------------------------------------------
# Exceptions
# ---------------------------------------------------------------------------


class UnsupportedFormatError(ValueError):
    """The format is unknown, has no implementation of the operation, or is not allowed."""

    format: str | None = None


class AudioDecodeError(ValueError):
    """The data is not a valid file of its format."""

    format: str | None = None


class AudioLimitError(ValueError):
    """A tag or a picture is larger than `max_tag_bytes` allows."""

    format: str | None = None


# ---------------------------------------------------------------------------
# Validation helpers
# ---------------------------------------------------------------------------


def _one_of(names: tuple[str, ...]) -> str:
    quoted = [f"'{name}'" for name in names]
    if len(quoted) <= 1:
        return "".join(quoted)
    if len(quoted) == 2:
        return f"{quoted[0]} or {quoted[1]}"
    return f"{', '.join(quoted[:-1])}, or {quoted[-1]}"


def _parse_name(option: str, value: Any, names: tuple[str, ...], index: dict[str, int]) -> int:
    if not isinstance(value, str):
        raise TypeError(f"{option} must be a string")
    code = index.get(value)
    if code is None:
        raise ValueError(f"{option} must be {_one_of(names)}, not '{value}'")
    return code


def _bytes_of(data: Any) -> bytes:
    if type(data) is bytes:
        return data
    if isinstance(data, bytes):
        return bytes(data)
    if isinstance(data, str):
        raise TypeError("expected a bytes-like object, not str")
    try:
        view = memoryview(data)
    except TypeError:
        raise TypeError(f"expected a bytes-like object, not {type(data).__name__}") from None
    try:
        return view.tobytes()
    finally:
        view.release()


def _parse_formats(names: Any) -> tuple[int, ...] | None:
    if names is None:
        return None
    message = "formats must be a sequence of format names, for example ['mp3']"
    if isinstance(names, str):
        raise TypeError(f"{message}, not a string")
    try:
        iterator = iter(names)
    except TypeError:
        raise TypeError(message) from None
    codes: list[int] = []
    for item in iterator:
        if not isinstance(item, str):
            raise TypeError(message)
        code = _FORMAT_INDEX.get(item)
        if code is None:
            raise ValueError(f"unknown audio format '{item}'")
        codes.append(code)
    return tuple(codes)


def _build_read_info_options(
    formats: Any,
    tags: Any,
    pictures: Any,
    duration: Any,
    max_tag_bytes: Any,
) -> tuple[tuple[int, ...] | None, bool, int, int, int] | None:
    if (
        formats is None
        and (tags is None or tags is True)
        and (pictures is None or pictures == "info")
        and (duration is None or duration == "fast")
        and (max_tag_bytes is None or max_tag_bytes is DEFAULT_MAX_TAG_BYTES)
    ):
        return None
    fmt_codes = _parse_formats(formats)
    if tags is None:
        tags_val = True
    elif isinstance(tags, bool):
        tags_val = tags
    else:
        raise TypeError("tags must be a bool")
    pic = (
        1
        if pictures is None or pictures == "info"
        else _parse_name("pictures", pictures, _PICTURE_MODES, _PICTURE_MODE_INDEX)
    )
    dur = (
        0
        if duration is None or duration == "fast"
        else _parse_name("duration", duration, _DURATION_MODES, _DURATION_MODE_INDEX)
    )
    if max_tag_bytes is None:
        max_bytes = DEFAULT_MAX_TAG_BYTES
    else:
        if not isinstance(max_tag_bytes, int) or isinstance(max_tag_bytes, bool):
            raise TypeError("max_tag_bytes must be an int")
        if not (0 <= max_tag_bytes <= _MAX_U64):
            raise ValueError("max_tag_bytes must be a non-negative integer")
        max_bytes = max_tag_bytes
    return (fmt_codes, tags_val, pic, dur, max_bytes)


# ---------------------------------------------------------------------------
# Classes
# ---------------------------------------------------------------------------


class _Frozen:
    __slots__ = ()

    def __setattr__(self, name: str, value: Any) -> None:
        raise AttributeError(f"attribute '{name}' of '{type(self).__name__}' objects is not writable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError(f"attribute '{name}' of '{type(self).__name__}' objects is not writable")


class DetectedFormat(_Frozen):
    """A format identified by `detect`."""

    __slots__ = ("_format", "_mime_type")

    def __new__(cls, *args: Any, **kwargs: Any) -> DetectedFormat:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _make(cls, fmt: str, mime_type: str) -> DetectedFormat:
        obj = _NEW(cls)
        _SETATTR(obj, "_format", fmt)
        _SETATTR(obj, "_mime_type", mime_type)
        return obj

    @property
    def format(self) -> str:
        """The stable lowercase identifier of the format, for example `"mp3"`."""
        return self._format

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""
        return self._mime_type

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, DetectedFormat):
            return NotImplemented
        return self._format == other._format and self._mime_type == other._mime_type

    def __hash__(self) -> int:
        return hash((self._format, self._mime_type))

    def __repr__(self) -> str:
        return f"DetectedFormat(format='{self._format}', mime_type='{self._mime_type}')"


class FormatSupport(_Frozen):
    """The operations that are available for a format."""

    __slots__ = ("_format", "_mime_type", "_read_info", "_write_tags")

    def __new__(cls, *args: Any, **kwargs: Any) -> FormatSupport:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _make(cls, fmt: str, mime_type: str, read_info: bool, write_tags: bool) -> FormatSupport:
        obj = _NEW(cls)
        _SETATTR(obj, "_format", fmt)
        _SETATTR(obj, "_mime_type", mime_type)
        _SETATTR(obj, "_read_info", read_info)
        _SETATTR(obj, "_write_tags", write_tags)
        return obj

    @property
    def format(self) -> str:
        """The format."""
        return self._format

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""
        return self._mime_type

    @property
    def read_info(self) -> bool:
        """`read_audio_info` can read files of the format."""
        return self._read_info

    @property
    def write_tags(self) -> bool:
        """The tags of files of the format can be written. False for every format today."""
        return self._write_tags

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, FormatSupport):
            return NotImplemented
        return (
            self._format == other._format
            and self._mime_type == other._mime_type
            and self._read_info == other._read_info
            and self._write_tags == other._write_tags
        )

    def __repr__(self) -> str:
        return (
            f"FormatSupport(format='{self._format}', read_info={self._read_info}, "
            f"write_tags={self._write_tags})"
        )


class CommonTags(_Frozen):
    """The first value of each common tag. A tag that the file does not have is None."""

    __slots__ = ("_raw",)

    def __new__(cls, *args: Any, **kwargs: Any) -> CommonTags:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def title(self) -> str | None:
        return self._raw[0]

    @property
    def artist(self) -> str | None:
        return self._raw[1]

    @property
    def album(self) -> str | None:
        return self._raw[2]

    @property
    def album_artist(self) -> str | None:
        return self._raw[3]

    @property
    def track_number(self) -> int | None:
        return self._raw[4]

    @property
    def track_total(self) -> int | None:
        return self._raw[5]

    @property
    def disc_number(self) -> int | None:
        return self._raw[6]

    @property
    def disc_total(self) -> int | None:
        return self._raw[7]

    @property
    def date(self) -> str | None:
        """The release date, as the file stores it, for example "2024" or "2024-05-01"."""
        return self._raw[8]

    @property
    def year(self) -> int | None:
        """The first four digits of `date`."""
        return self._raw[9]

    @property
    def genre(self) -> str | None:
        return self._raw[10]

    @property
    def composer(self) -> str | None:
        return self._raw[11]

    @property
    def comment(self) -> str | None:
        return self._raw[12]

    @property
    def lyrics(self) -> str | None:
        return self._raw[13]

    @property
    def compilation(self) -> bool | None:
        return self._raw[14]

    @property
    def bpm(self) -> float | None:
        return self._raw[15]

    @property
    def isrc(self) -> str | None:
        return self._raw[16]

    @property
    def copyright(self) -> str | None:
        return self._raw[17]

    @property
    def publisher(self) -> str | None:
        return self._raw[18]

    @property
    def encoder(self) -> str | None:
        return self._raw[19]

    def __repr__(self) -> str:
        r = self._raw
        return f"CommonTags(title={r[0]!r}, artist={r[1]!r}, album={r[2]!r})"


_SET_COMMON_RAW = CommonTags._raw.__set__


def _make_common(raw: tuple[Any, ...]) -> CommonTags:
    obj = _NEW(CommonTags)
    _SET_COMMON_RAW(obj, raw)
    return obj


class Picture(_Frozen):
    """A picture in a tag, for example the front cover."""

    __slots__ = ("_raw",)

    def __new__(cls, *args: Any, **kwargs: Any) -> Picture:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def picture_type(self) -> str:
        """The type of the picture, for example "front-cover"."""
        return self._raw[0]

    @property
    def mime_type(self) -> str:
        """The MIME type. When the tag does not give it, the detected MIME type or ""."""
        return self._raw[1]

    @property
    def description(self) -> str:
        """The description of the picture. Often empty."""
        return self._raw[2]

    @property
    def size(self) -> int:
        """The size of the picture data in bytes."""
        return self._raw[3]

    @property
    def data(self) -> bytes | None:
        """The picture data when `pictures` is "data". Otherwise None."""
        return self._raw[4]

    def __repr__(self) -> str:
        r = self._raw
        return f"Picture(picture_type='{r[0]}', mime_type='{r[1]}', size={r[3]})"


_SET_PICTURE_RAW = Picture._raw.__set__


def _make_picture(raw: tuple[Any, ...]) -> Picture:
    obj = _NEW(Picture)
    _SET_PICTURE_RAW(obj, raw)
    return obj


class TagEntry(_Frozen):
    """A text entry of a tag block, with the key that the format uses, for example "TIT2" or "©nam"."""

    __slots__ = ("_raw",)

    def __new__(cls, *args: Any, **kwargs: Any) -> TagEntry:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def key(self) -> str:
        return self._raw[0]

    @property
    def values(self) -> list[str]:
        return list(self._raw[1])

    def __repr__(self) -> str:
        r = self._raw
        return f"TagEntry(key={r[0]!r}, values={list(r[1])!r})"


_SET_TAG_ENTRY_RAW = TagEntry._raw.__set__


def _make_tag_entry(raw: tuple[str, tuple[str, ...]]) -> TagEntry:
    obj = _NEW(TagEntry)
    _SET_TAG_ENTRY_RAW(obj, raw)
    return obj


class TagBlock(_Frozen):
    """A tag block of the file, with its text entries in the order of the file."""

    __slots__ = ("_kind", "_version", "_entries")

    def __new__(cls, *args: Any, **kwargs: Any) -> TagBlock:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def kind(self) -> str:
        """The kind of the block, for example "id3v2"."""
        return self._kind

    @property
    def version(self) -> str | None:
        """The version of the tag format, for example "2.4" for ID3v2.4."""
        return self._version

    @property
    def entries(self) -> list[TagEntry]:
        return list(self._entries)

    def __repr__(self) -> str:
        return f"TagBlock(kind='{self._kind}', entries={len(self._entries)})"


_SET_TAG_BLOCK_KIND = TagBlock._kind.__set__
_SET_TAG_BLOCK_VERSION = TagBlock._version.__set__
_SET_TAG_BLOCK_ENTRIES = TagBlock._entries.__set__


def _make_tag_block(raw: tuple[str, str | None, tuple[Any, ...]]) -> TagBlock:
    obj = _NEW(TagBlock)
    _SET_TAG_BLOCK_KIND(obj, raw[0])
    _SET_TAG_BLOCK_VERSION(obj, raw[1])
    _SET_TAG_BLOCK_ENTRIES(obj, tuple(_make_tag_entry(e) for e in raw[2]))
    return obj


class AudioInfo(_Frozen):
    """The properties of the audio stream and the tags of an audio file."""

    __slots__ = ("_raw", "_common", "_pictures", "_tag_blocks")

    def __new__(cls, *args: Any, **kwargs: Any) -> AudioInfo:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def format(self) -> str:
        """The format of the file."""
        return _FORMAT_NAMES[self._raw[0]]

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""
        return _FORMAT_MIMES[self._raw[0]]

    @property
    def codec(self) -> str | None:
        """The codec of the audio stream, for example "aac"."""
        return self._raw[1]

    @property
    def duration(self) -> float | None:
        """The duration in seconds."""
        return self._raw[2]

    @property
    def duration_exact(self) -> bool:
        """True when the file stores the duration. False when it is an estimate from the bitrate."""
        return self._raw[3]

    @property
    def sample_frames(self) -> int | None:
        """The number of samples in each channel."""
        return self._raw[4]

    @property
    def sample_rate(self) -> int | None:
        """The sample rate in Hz."""
        return self._raw[5]

    @property
    def channels(self) -> int | None:
        """The number of channels."""
        return self._raw[6]

    @property
    def bits_per_sample(self) -> int | None:
        """The number of bits of each sample, for a lossless codec."""
        return self._raw[7]

    @property
    def bitrate(self) -> int | None:
        """The average bitrate in bits per second."""
        return self._raw[8]

    @property
    def common(self) -> CommonTags:
        """The first value of each common tag."""
        return self._common

    @property
    def tags(self) -> dict[str, list[str]]:
        """The normalized tags of every tag block. Each access returns a new dict."""
        return {k: list(v) for k, v in self._raw[10]}

    @property
    def pictures(self) -> list[Picture]:
        """The pictures of every tag block, in the order of the file."""
        return list(self._pictures)

    @property
    def tag_blocks(self) -> list[TagBlock]:
        """The tag blocks, in the order of the file."""
        return list(self._tag_blocks)

    def __repr__(self) -> str:
        r = self._raw
        return f"AudioInfo(format='{_FORMAT_NAMES[r[0]]}', codec={r[1]!r}, duration={r[2]!r})"


_SET_INFO_RAW = AudioInfo._raw.__set__
_SET_INFO_COMMON = AudioInfo._common.__set__
_SET_INFO_PICTURES = AudioInfo._pictures.__set__
_SET_INFO_BLOCKS = AudioInfo._tag_blocks.__set__


class Mp3Info(AudioInfo):
    """The info of an MP3 file."""

    __slots__ = ()

    @property
    def mpeg_version(self) -> Literal["1", "2", "2.5"]:
        """The MPEG version."""
        return self._raw[13]

    @property
    def layer(self) -> int:
        """The layer: 1, 2, or 3."""
        return self._raw[14]

    @property
    def channel_mode(self) -> Literal["stereo", "joint-stereo", "dual-channel", "mono"]:
        """The channel mode."""
        return self._raw[15]

    @property
    def vbr_header(self) -> Literal["xing", "info", "vbri"] | None:
        """The header in the first frame that stores the number of frames."""
        return self._raw[16]

    @property
    def encoder(self) -> str | None:
        """The encoder in the LAME tag, for example "LAME3.100"."""
        return self._raw[17]


class FlacInfo(AudioInfo):
    """The info of a FLAC file."""

    __slots__ = ()

    @property
    def md5(self) -> str | None:
        """The MD5 hash of the decoded audio in hexadecimal, or None."""
        return self._raw[13]


def _info_from_native(raw: tuple[Any, ...]) -> AudioInfo:
    n = len(raw)
    obj = _NEW(Mp3Info if n == 18 else FlacInfo if n == 14 else AudioInfo)
    _SET_INFO_RAW(obj, raw)
    _SET_INFO_COMMON(obj, _make_common(raw[9]))
    _SET_INFO_PICTURES(obj, tuple(_make_picture(p) for p in raw[11]))
    _SET_INFO_BLOCKS(obj, tuple(_make_tag_block(b) for b in raw[12]))
    return obj


# ---------------------------------------------------------------------------
# Module constants derived from the native crate
# ---------------------------------------------------------------------------


def _load_support() -> tuple[
    tuple[FormatSupport, ...],
    tuple[DetectedFormat, ...],
    tuple[str, ...],
    tuple[str, ...],
    dict[str, int],
]:
    support: list[FormatSupport] = []
    detected: list[DetectedFormat] = []
    names: list[str] = []
    mimes: list[str] = []
    index: dict[str, int] = {}
    for i, line in enumerate(_invoke(_OP_FORMAT_SUPPORT, ()).split("\n")):
        fmt, mime, flags_s = line.split("\t")
        bits = int(flags_s)
        support.append(FormatSupport._make(fmt, mime, bool(bits & 1), bool(bits & 2)))
        detected.append(DetectedFormat._make(fmt, mime))
        names.append(fmt)
        mimes.append(mime)
        index[fmt] = i
    return tuple(support), tuple(detected), tuple(names), tuple(mimes), index


FORMAT_SUPPORT, _DETECTED_BY_INDEX, _FORMAT_NAMES, _FORMAT_MIMES, _FORMAT_INDEX = _load_support()


# ---------------------------------------------------------------------------
# Functions
# ---------------------------------------------------------------------------


def detect(data: Any) -> DetectedFormat | None:
    """Identifies the audio format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """
    idx = _invoke(_OP_DETECT, (data if type(data) is bytes else _bytes_of(data),))
    return None if idx is None else _DETECTED_BY_INDEX[idx]


def detect_prefix_len(data: Any) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """
    return _invoke(_OP_DETECT_PREFIX_LEN, (data if type(data) is bytes else _bytes_of(data),))


def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the audio format of the file at `path`. Reads only the leading
    bytes that `detect_prefix_len` asks for.

    Returns `None` when the format is not recognized.
    """
    idx = _invoke(_OP_DETECT_FILE, (path,))
    return None if idx is None else _DETECTED_BY_INDEX[idx]


def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the audio format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """
    if not f.seekable():
        raise io.UnsupportedOperation(
            "the file object is not seekable; read a prefix of detect_prefix_len(data) bytes and call detect"
        )
    position = f.tell()
    data = bytearray()
    try:
        while True:
            needed = _invoke(_OP_DETECT_PREFIX_LEN, (bytes(data),))
            if len(data) >= needed:
                break
            while len(data) < needed:
                chunk = f.read(needed - len(data))
                if chunk is None:
                    raise BlockingIOError("the file object is in non-blocking mode and has no data")
                if not isinstance(chunk, bytes):
                    raise TypeError(f"expected bytes from read(), not {type(chunk).__name__}")
                if not chunk:
                    return detect(bytes(data))
                data += chunk
    finally:
        f.seek(position)
    return detect(bytes(data))


def supported_formats() -> list[str]:
    """Returns the identifiers of every format that `detect` can return."""
    return list(_FORMAT_NAMES)


def read_audio_info(
    data: Any,
    *,
    formats: Sequence[str] | None = None,
    tags: bool | None = True,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = DEFAULT_MAX_TAG_BYTES,
) -> AudioInfo:
    """Reads the properties of the audio stream and the tags of an audio file."""
    raw = data if type(data) is bytes else _bytes_of(data)
    opts = _build_read_info_options(formats, tags, pictures, duration, max_tag_bytes)
    return _info_from_native(_invoke(_OP_READ_AUDIO_INFO, (raw, opts)))


def read_audio_info_file(
    path: str | os.PathLike[str],
    *,
    formats: Sequence[str] | None = None,
    tags: bool | None = True,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = DEFAULT_MAX_TAG_BYTES,
) -> AudioInfo:
    """Reads the properties of the audio stream and the tags of the audio file at `path`."""
    opts = _build_read_info_options(formats, tags, pictures, duration, max_tag_bytes)
    return _info_from_native(_invoke(_OP_READ_AUDIO_INFO_FILE, (path, opts)))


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
