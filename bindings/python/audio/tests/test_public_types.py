from typing import get_args

from anyfiles_audio import AudioCodec, AudioFormat, PictureType, TagBlockKind, TagKey, supported_formats


def test_public_identifiers() -> None:
    assert set(get_args(AudioFormat)) == set(supported_formats())
    assert "pcm" in get_args(AudioCodec)
    assert "front-cover" in get_args(PictureType)
    assert "title" in get_args(TagKey)
    assert "id3v2" in get_args(TagBlockKind)
