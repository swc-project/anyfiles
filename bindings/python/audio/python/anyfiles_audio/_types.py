"""Public audio format, codec, and tag identifiers."""

from typing import Literal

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
    "amr-nb",
    "amr-wb",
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
