import os
from collections.abc import Callable, Sequence
from datetime import datetime
from fractions import Fraction
from typing import Any, BinaryIO, Final, Literal, Protocol, final

# Any object that supports the buffer protocol: bytes, bytearray, memoryview,
# or an array, for example a NumPy array.
from typing_extensions import Buffer

VideoFormat = Literal["mp4", "mov", "3gp", "webm", "mkv", "avi", "flv", "ts", "mpg"]
StreamKind = Literal["video", "audio", "subtitle", "data", "attachment"]
HdrFormat = Literal["hdr10", "hdr10+", "hlg", "dolby-vision"]
FieldOrder = Literal["progressive", "tt", "bb", "tb", "bt"]
Stereo3dView = Literal["packed", "left", "right", "unspecified"]
Stereo3dEye = Literal["none", "left", "right"]
Stereo3dType = Literal[
    "2D", "side by side", "top and bottom", "frame alternate", "checkerboard",
    "side by side (quincunx subsampling)", "interleaved lines",
    "interleaved columns", "unspecified",
]

class VideoError(ValueError):
    """The base class of the errors of this package."""
    format: VideoFormat | None

class UnsupportedFormatError(VideoError):
    """The format is unknown, cannot be read, or is not in `formats`."""
    detected: "DetectedFile | None"
    """What `anyfiles.detect` found, for example an MP3 or a PNG file. None when unknown."""

class VideoDecodeError(VideoError):
    """A container header is not valid."""

class VideoLimitError(VideoError):
    """A header is larger than `max_header_bytes`."""

@final
class DetectedFile:
    """What `anyfiles.detect` found for a file that this package cannot read."""
    family: Final[str]
    format: Final[str]
    mime_type: Final[str]
    def to_dict(self) -> dict[str, Any]: ...

@final
class FormatSupport:
    """What the read functions can do with a format."""
    @property
    def format(self) -> VideoFormat:
        """The format."""
    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""
    @property
    def long_name(self) -> str:
        """The FFmpeg long name, for example "QuickTime / MOV"."""
    @property
    def read_info(self) -> bool:
        """`read_video_info` can read files of the format."""

FORMAT_SUPPORT: Final[tuple[FormatSupport, ...]]
DEFAULT_MAX_HEADER_BYTES: Final[int]
DEFAULT_PROBE_SIZE: Final[int]

# Every result class below is frozen: each attribute is read-only (`Final`
# in the stub, a property at run time). Each class supports `to_dict()`, `==`,
# `repr()`, `copy`, and `pickle`. `to_dict()` gives the same shape as the
# Node.js JSON, with snake_case keys: a Fraction becomes
# {"numerator": n, "denominator": d}, a datetime the same ISO 8601 string as
# Node.js `creationTime`, and each stream dict has `kind`. `bytes` values
# (only with attachment_data=True) stay bytes, so `json.dumps` needs
# attachment_data=False or a `default=` handler.

@final
class Disposition:
    """The flags of a stream, with the meaning of the FFmpeg disposition flags."""
    default: Final[bool]; dub: Final[bool]; original: Final[bool]
    comment: Final[bool]; lyrics: Final[bool]; karaoke: Final[bool]
    forced: Final[bool]; hearing_impaired: Final[bool]
    visual_impaired: Final[bool]; clean_effects: Final[bool]
    attached_picture: Final[bool]; timed_thumbnails: Final[bool]
    captions: Final[bool]; descriptions: Final[bool]; metadata: Final[bool]
    dependent: Final[bool]; still_image: Final[bool]
    non_diegetic: Final[bool]; multilayer: Final[bool]
    def to_dict(self) -> dict[str, bool]: ...

@final
class Attachment:
    """A file attached to the container."""
    file_name: Final[str | None]; mime_type: Final[str]
    description: Final[str | None]; size: Final[int]; data: Final[bytes | None]
    def to_dict(self) -> dict[str, Any]: ...

@final
class MasteringDisplay:
    """The mastering display color volume (SMPTE ST 2086)."""
    red: Final[tuple[float, float]]; green: Final[tuple[float, float]]
    blue: Final[tuple[float, float]]; white_point: Final[tuple[float, float]]
    min_luminance: Final[float]; max_luminance: Final[float]
    def to_dict(self) -> dict[str, Any]: ...

@final
class ContentLightLevel:
    """The content light level (CTA-861.3)."""
    max_cll: Final[int]; max_fall: Final[int]
    def to_dict(self) -> dict[str, Any]: ...

@final
class DolbyVisionConfig:
    """The Dolby Vision configuration record."""
    profile: Final[int]; level: Final[int]; rpu_present: Final[bool]
    el_present: Final[bool]; bl_present: Final[bool]
    bl_signal_compatibility_id: Final[int]
    def to_dict(self) -> dict[str, Any]: ...

@final
class Stereo3d:
    """Stereo 3D, with the names that ffprobe prints."""
    type: Final[Stereo3dType]; inverted: Final[bool]; view: Final[Stereo3dView]
    primary_eye: Final[Stereo3dEye]; baseline: Final[int | None]
    horizontal_disparity_adjustment: Final[Fraction | None]
    horizontal_field_of_view: Final[Fraction | None]
    def to_dict(self) -> dict[str, Any]: ...

@final
class Spherical:
    """Spherical (360°) video, with the names that ffprobe prints."""
    projection: Final[str]; yaw: Final[float]; pitch: Final[float]
    roll: Final[float]; bounds: Final[tuple[int, int, int, int] | None]
    padding: Final[int | None]
    def to_dict(self) -> dict[str, Any]: ...

class Stream:
    """The base class of the stream classes. Same fields as Node.js StreamBase."""
    @property
    def index(self) -> int:
        """The index of the stream. Equal to the FFmpeg stream index."""
    @property
    def id(self) -> int | None:
        """The MP4 track ID, the Matroska track number, the MPEG-TS PID, or the MPEG-PS
        stream ID."""
    @property
    def kind(self) -> StreamKind: ...
    @property
    def codec(self) -> str | None:
        """The FFmpeg codec name, for example "h264", "pcm_s16le", or "mov_text"."""
    @property
    def codec_long_name(self) -> str | None:
        """The FFmpeg long name of the codec."""
    @property
    def codec_tag(self) -> str | None:
        """The sample-entry type, the FourCC, or the Matroska CodecID."""
    @property
    def codec_string(self) -> str | None:
        """The RFC 6381 codec string in the form of the W3C WebCodecs codec registry,
        for example "avc1.64001f"."""
    @property
    def profile(self) -> str | None:
        """The profile with the FFmpeg name, for example "High"."""
    @property
    def level(self) -> str | None:
        """The level as text, for example "4.1"."""
    @property
    def level_idc(self) -> int | None:
        """The level as the integer of ffprobe `level`."""
    @property
    def time_base(self) -> Fraction | None:
        """The time base of the timestamps, for example 1/90000."""
    @property
    def start_time(self) -> float | None:
        """The time of the first sample in seconds, after the edit list."""
    @property
    def start_pts(self) -> int | None:
        """`start_time` in `time_base` units (ffprobe `start_pts`)."""
    @property
    def duration(self) -> float | None:
        """The duration in seconds."""
    @property
    def duration_ts(self) -> int | None:
        """`duration` in `time_base` units (ffprobe `duration_ts`)."""
    @property
    def bitrate(self) -> int | None:
        """The average bitrate in bits per second."""
    @property
    def frame_count(self) -> int | None:
        """The number of frames (video) or packets (other kinds)."""
    @property
    def size(self) -> int | None:
        """The size of the stream data in bytes."""
    @property
    def language(self) -> str | None:
        """The ISO 639-2 language code as FFmpeg reports it, for example "eng" or
        "und"."""
    @property
    def language_tag(self) -> str | None:
        """The language as a normalized BCP 47 tag, for example "en"."""
    @property
    def title(self) -> str | None:
        """The Matroska track name or the MP4 user-data name."""
    @property
    def disposition(self) -> Disposition: ...
    @property
    def encrypted(self) -> bool:
        """The stream is encrypted."""
    @property
    def attachment(self) -> Attachment | None:
        """The attachment data, for an attached picture or an attachment stream."""
    @property
    def tags(self) -> dict[str, str]:
        """A new dict at each access."""
    def to_dict(self) -> dict[str, Any]: ...

@final
class VideoStream(Stream):
    """A video stream."""
    @property
    def kind(self) -> Literal["video"]: ...
    @property
    def width(self) -> int | None:
        """The coded width after the cropping that the codec signals."""
    @property
    def height(self) -> int | None: ...
    @property
    def display_width(self) -> int | None:
        """The size that a player shows."""
    @property
    def display_height(self) -> int | None: ...
    @property
    def sample_aspect_ratio(self) -> Fraction | None: ...
    @property
    def display_aspect_ratio(self) -> Fraction | None: ...
    @property
    def rotation(self) -> Literal[0, 90, 180, 270]:
        """Degrees clockwise to turn the coded picture so that it is upright."""
    @property
    def mirrored(self) -> bool:
        """The display matrix also mirrors the picture horizontally."""
    @property
    def frame_rate(self) -> float | None:
        """The average frame rate (ffprobe `avg_frame_rate`) as a float."""
    @property
    def frame_rate_rational(self) -> Fraction | None:
        """The average frame rate as a Fraction."""
    @property
    def base_frame_rate(self) -> Fraction | None:
        """The base frame rate (ffprobe `r_frame_rate`)."""
    @property
    def guessed_frame_rate(self) -> Fraction | None:
        """The frame rate of `av_guess_frame_rate`."""
    @property
    def variable_frame_rate(self) -> bool | None:
        """CFR or VFR with the rules of MediaInfo. None when unknown."""
    @property
    def bit_depth(self) -> int | None: ...
    @property
    def chroma_subsampling(self) -> Literal["4:2:0", "4:2:2", "4:4:4", "4:0:0"] | None: ...
    @property
    def pixel_format(self) -> str | None:
        """The FFmpeg pixel format, for example "yuv420p"."""
    @property
    def color_primaries(self) -> str | None: ...
    @property
    def color_transfer(self) -> str | None: ...
    @property
    def color_space(self) -> str | None: ...
    @property
    def color_range(self) -> Literal["tv", "pc"] | None: ...
    @property
    def hdr_formats(self) -> tuple[HdrFormat, ...]:
        """Every HDR format of the stream. Empty for SDR."""
    @property
    def mastering_display(self) -> MasteringDisplay | None: ...
    @property
    def content_light_level(self) -> ContentLightLevel | None: ...
    @property
    def dolby_vision(self) -> DolbyVisionConfig | None: ...
    @property
    def tier(self) -> Literal["main", "high"] | None:
        """"main" or "high" for HEVC, VVC, and AV1."""
    @property
    def has_b_frames(self) -> bool | None: ...
    @property
    def interlaced(self) -> bool | None: ...
    @property
    def field_order(self) -> FieldOrder | None:
        """The FFmpeg field order."""
    @property
    def has_alpha(self) -> bool | None:
        """The video has an alpha channel."""
    @property
    def closed_captions(self) -> bool | None:
        """The video carries closed captions (A/53)."""
    @property
    def stereo3d(self) -> Stereo3d | None: ...
    @property
    def spherical(self) -> Spherical | None: ...

@final
class AudioStream(Stream):
    """An audio stream."""
    @property
    def kind(self) -> Literal["audio"]: ...
    @property
    def sample_rate(self) -> int | None: ...
    @property
    def channels(self) -> int | None: ...
    @property
    def channel_layout(self) -> str | None:
        """The FFmpeg channel layout name, for example "stereo"."""
    @property
    def bits_per_sample(self) -> int | None:
        """The bits of each stored sample for PCM and lossless codecs."""

@final
class SubtitleStream(Stream):
    """A subtitle stream."""
    @property
    def kind(self) -> Literal["subtitle"]: ...

@final
class DataStream(Stream):
    @property
    def kind(self) -> Literal["data"]: ...

@final
class AttachmentStream(Stream):
    @property
    def kind(self) -> Literal["attachment"]: ...

AnyStream = VideoStream | AudioStream | SubtitleStream | DataStream | AttachmentStream

@final
class Chapter:
    id: Final[int]; start: Final[float]; end: Final[float]
    title: Final[str | None]
    @property
    def tags(self) -> dict[str, str]: ...
    def to_dict(self) -> dict[str, Any]: ...

@final
class Location:
    """A geographic location."""
    latitude: Final[float]; longitude: Final[float]; altitude: Final[float | None]
    def to_dict(self) -> dict[str, Any]: ...

class VideoInfo:
    """The info of a video file. The class of AVI, FLV, MPEG-TS, and MPEG-PS files, and
    the base class of `Mp4Info` and `MatroskaInfo`."""
    @property
    def format(self) -> VideoFormat: ...
    @property
    def format_long_name(self) -> str:
        """The FFmpeg long name of the format."""
    @property
    def mime_type(self) -> str:
        """The MIME type."""
    @property
    def codecs(self) -> str | None:
        """The `codecs` parameter: the `codec_string` of each stream that has one,
        joined with ","."""
    @property
    def size(self) -> int | None:
        """The size of the input in bytes."""
    @property
    def truncated(self) -> bool:
        """The input ends before the end that the container declares."""
    @property
    def duration(self) -> float | None:
        """The duration in seconds (ffprobe `format.duration`)."""
    @property
    def duration_exact(self) -> bool:
        """The container stores the duration, or `scan` measured it."""
    @property
    def start_time(self) -> float | None: ...
    @property
    def bitrate(self) -> int | None:
        """The overall bitrate: size × 8 / duration."""
    @property
    def streams(self) -> tuple[AnyStream, ...]:
        """Every stream, in FFmpeg stream order."""
    @property
    def video(self) -> VideoStream | None:
        """The default video stream, or the first video stream that is not an attached
        picture."""
    @property
    def audio(self) -> AudioStream | None:
        """The default audio stream, or the first audio stream."""
    @property
    def tags(self) -> dict[str, str]:
        """A new dict at each access."""
    @property
    def creation_time(self) -> datetime | None:
        """A timezone-aware datetime in UTC."""
    @property
    def modification_time(self) -> datetime | None: ...
    @property
    def location(self) -> Location | None: ...
    @property
    def timecode(self) -> str | None:
        """The start timecode, "HH:MM:SS:FF" or "HH:MM:SS;FF" for drop frame."""
    @property
    def chapters(self) -> tuple[Chapter, ...]: ...
    def to_dict(self) -> dict[str, Any]: ...

@final
class Mp4Info(VideoInfo):
    """The info of an MP4, M4A, MOV, or 3GP file."""
    @property
    def major_brand(self) -> str | None:
        """The major brand with its padding, for example "qt  "."""
    @property
    def minor_version(self) -> int | None: ...
    @property
    def compatible_brands(self) -> tuple[str, ...]: ...
    @property
    def fast_start(self) -> bool:
        """The `moov` box comes before the first `mdat` box."""
    @property
    def fragmented(self) -> bool:
        """The `moov` box has an `mvex` box."""
    @property
    def all_fragments_read(self) -> bool:
        """For a fragmented MP4: whether the fragment values cover every fragment.
        True for a file that is not fragmented."""
    @property
    def timescale(self) -> int:
        """The time scale of the `mvhd` box."""

@final
class MatroskaInfo(VideoInfo):
    """The info of a Matroska or WebM file."""
    @property
    def doc_type(self) -> str: ...
    @property
    def doc_type_version(self) -> int: ...
    @property
    def muxing_app(self) -> str | None: ...
    @property
    def writing_app(self) -> str | None: ...

class ReadableBinary(Protocol):
    """A binary file object. `seek`, `tell`, and `seekable` are optional."""
    def read(self, size: int = ..., /) -> bytes: ...

def read_video_info(
    data: Buffer,
    *,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo:
    """Reads the container metadata and the stream metadata of the video file
    in `data`. Does not decode media data."""

def read_video_info_file(
    path: str | bytes | os.PathLike[str] | os.PathLike[bytes],
    *,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo:
    """Reads the container metadata and the stream metadata of the video file
    at `path`. Reads only the ranges that it needs."""

def read_video_info_stream(
    f: ReadableBinary,
    *,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo:
    """Reads from the current position of `f`. When `f` has `seek` and `tell`
    and `seekable()` is not false, seeks to the ranges that it needs and seeks
    back to the start position at the end. Otherwise reads forward. A text
    file raises TypeError."""

def read_video_info_source(
    read: Callable[[int, int], Buffer],
    *,
    size: int | None = None,
    block_size: int | None = 262144,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo:
    """`read(offset, length)` returns the bytes at `offset` as any buffer
    (bytes, bytearray, memoryview); more than `length` is allowed, fewer only
    at the end. Called with the GIL held, from the calling thread, for aligned
    blocks of at least `block_size` bytes.

    See "Timeout" in Behavior for the `timeout` keyword of all four
    functions."""

# Detection

@final
class DetectedFormat:
    """A format identified by `detect`."""

    @property
    def format(self) -> str:
        """The stable lowercase identifier of the format, for example `"mp4"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

def detect(data: bytes) -> DetectedFormat | None:
    """Identifies the video format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """

def detect_prefix_len(data: bytes) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """

def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the video format of the file at `path`. Reads only the leading
    bytes that `detect_prefix_len` asks for.

    Returns `None` when the format is not recognized.
    """

def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the video format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """

def supported_formats() -> list[str]:
    """Returns the identifiers of every format that `detect` can return."""
