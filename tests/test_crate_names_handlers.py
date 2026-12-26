"""The crates of the method handlers say so in their name (MEDULLA-CONTRACT-R085.3)."""

from __future__ import annotations

import importlib.util
import subprocess
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine, pytest.mark.spec("MEDULLA-CONTRACT-R085.3")]
ROOT = Path(__file__).resolve().parents[1]
_SPEC = importlib.util.spec_from_file_location(
    "check_crate_graph", ROOT / "scripts" / "check_crate_graph.py"
)
assert _SPEC is not None and _SPEC.loader is not None
check_crate_graph = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(check_crate_graph)
# Built from two parts, so that this file does not hold what it looks for.
LETTER = "medulla[-_]" + "h[-_][a-z]"


def test_no_file_names_a_handler_crate_by_the_letter() -> None:
    """Released sections of the changelog keep the names of their time."""
    found = subprocess.run(
        ["git", "grep", "-nIE", LETTER, "--", ".", ":!CHANGELOG.md", ":!vendor"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    assert found.returncode == 1, found.stdout[:2000] + found.stderr


def test_the_full_server_turns_on_every_handler_crate() -> None:
    assert check_crate_graph.features_map_one_to_one(ROOT) == []
