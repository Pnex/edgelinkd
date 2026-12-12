import pytest


@pytest.fixture
def user_dir(tmp_path):
    """The user directory of a spec (upstream `.testUserHome`), empty."""
    path = tmp_path / '.testUserHome'
    path.mkdir()
    return path
