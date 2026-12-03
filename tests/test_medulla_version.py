"""MEDULLA-CONTRACT-R070.2: the package exports ``medulla_version``."""

from importlib.metadata import version

import pytest

import medulla

pytestmark = pytest.mark.no_engine


@pytest.mark.spec("MEDULLA-CONTRACT-R070.2")
def test_version_is_exported_and_matches_the_distribution_metadata() -> None:
    assert medulla.medulla_version() == version("medulla")
    assert medulla.__version__ == medulla.medulla_version()
    assert "medulla_version" in medulla.__all__
    assert "__version__" in medulla.__all__
