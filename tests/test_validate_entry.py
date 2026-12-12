"""MEDULLA-CONTRACT-R083.1: one entry point, one results store keyed by tree SHA.

The bound test drives the mode parser and the store functions of
``scripts/validate.py`` against a temp directory: the three modes exist, the
store round-trips under a tree SHA, the write is atomic (a temporary file and
a rename, never a half-written entry), and the store directory is gitignored.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest
import validate

pytestmark = pytest.mark.no_engine

REPO_ROOT = Path(__file__).resolve().parents[1]


@pytest.mark.spec("MEDULLA-CONTRACT-R083.1")
def test_the_three_modes_exist_and_results_are_keyed_by_tree_sha(tmp_path):
    parser = validate.build_parser()

    # The three modes parse; an unknown mode is an argparse error.
    assert parser.parse_args(["full"]).mode == "full"
    assert parser.parse_args(["affected"]).mode == "affected"
    assert parser.parse_args(["targeted"]).mode == "targeted"
    with pytest.raises(SystemExit):
        parser.parse_args(["sideways"])

    # The store keys a run by its tree SHA and round-trips exactly.
    entry = {
        "schema": validate.STORE_SCHEMA,
        "tree_sha": "abc123",
        "updated": "2026-12-12T00:00:00Z",
        "pytest": {"tests": [{"nodeid": "tests/t.py::x", "status": "failed"}]},
    }
    validate.save_store(tmp_path, {"abc123": entry})
    assert validate.load_store(tmp_path) == {"abc123": entry}
    on_disk = json.loads((tmp_path / ".validate" / "last-results.json").read_text())
    assert on_disk["abc123"]["tree_sha"] == "abc123"

    # The write is atomic: no temporary file survives next to the store.
    leftovers = [p.name for p in (tmp_path / ".validate").iterdir()]
    assert leftovers == ["last-results.json"]

    # The newest entry is the one `targeted` reads.
    older = {"schema": 1, "updated": "2026-01-01T00:00:00Z"}
    newer = {"schema": 1, "updated": "2026-12-12T00:00:00Z"}
    assert validate.latest_entry({"old": older, "new": newer}) == ("new", newer)
    assert validate.latest_entry({}) is None

    # An unreadable store is an empty store, never a crash.
    (tmp_path / ".validate" / "last-results.json").write_text("{not json")
    assert validate.load_store(tmp_path) == {}

    # The store directory is gitignored (R083.1).
    gitignore = (REPO_ROOT / ".gitignore").read_text()
    assert any(line.strip() == ".validate/" for line in gitignore.splitlines())
