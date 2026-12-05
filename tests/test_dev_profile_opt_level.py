"""MEDULLA-CONTRACT-R073.1: own crates at opt-level 0, dependencies at opt-level 1."""

from __future__ import annotations

import re
from pathlib import Path

import pytest
import tomllib

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]


# spec: MEDULLA-CONTRACT-R073
@pytest.mark.spec("MEDULLA-CONTRACT-R073.1")
def test_workspace_crates_opt0_dependencies_opt1() -> None:
    text = (ROOT / "Cargo.toml").read_text()
    profile = tomllib.loads(text)["profile"]
    for name in ("dev", "test"):
        assert profile[name]["opt-level"] == 0, name
        assert profile[name]["package"]["*"] == {"opt-level": 1, "debug": False}, name
    # Every per-crate test override carries a comment naming the measured runtime.
    lines = text.splitlines()
    for index, line in enumerate(lines):
        match = re.match(r"\[profile\.test\.package\.(.+)\]", line)
        if match and match.group(1) != '"*"':
            assert lines[index - 1].lstrip().startswith("#"), line
