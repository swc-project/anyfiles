from inspect import Parameter, signature

from anyfiles_archive import create_archive, create_archive_file, create_archive_stream


def test_writer_keywords_match_stream_writer() -> None:
    expected = signature(create_archive_stream).parameters
    assert expected["format"].kind is Parameter.KEYWORD_ONLY
    assert expected["format"].default is Parameter.empty
    for writer in (create_archive, create_archive_file):
        parameters = signature(writer).parameters
        for name, parameter in expected.items():
            assert parameters[name] == parameter
        assert all(p.kind is not Parameter.VAR_KEYWORD for p in parameters.values())
