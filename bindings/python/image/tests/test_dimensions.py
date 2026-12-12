import pytest

from anyfiles_image import resize_dimensions


def test_resize_dimensions():
    assert resize_dimensions(4, 3, width=2) == (2, 2)
    assert resize_dimensions(4, 3, width=2, height=4) == (2, 4)
    assert resize_dimensions(4, 3, width=2, height=4, fit="inside") == (2, 2)
    assert resize_dimensions(4, 3, width=2, height=4, fit="outside") == (5, 4)
    with pytest.raises(ValueError):
        resize_dimensions(4, 3)
    with pytest.raises(ValueError):
        resize_dimensions(0, 3, height=1)
